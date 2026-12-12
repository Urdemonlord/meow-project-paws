use pulldown_cmark::{Event, Parser, Tag, TagEnd};
use paws_core::Document;

/// Renders Markdown to HTML with pulldown-cmark, sanitized: raw HTML
/// in the source is shown as text, never emitted as markup (stored
/// XSS, temuan 013), and link/image destinations with a dangerous
/// scheme are rewritten to `#`.
pub fn render_markdown_simple(md: &str) -> String {
    let parser = Parser::new(md);
    let mut html = String::new();
    pulldown_cmark::html::push_html(&mut html, sanitize_events(parser, false, &[]));
    html
}

/// Render Markdown for a chat message. Same sanitizing as
/// `render_markdown_simple`, plus external images are never loaded
/// automatically: an `http(s)://` or protocol-relative image becomes
/// a plain link with the alt text, so opening a channel cannot make
/// the browser fetch a sender-chosen URL (tracking pixel, IP leak).
/// Same-origin relative and `data:image` sources still render.
pub fn render_message_markdown(md: &str) -> String {
    render_message_markdown_with_mentions(md, &[])
}

/// `render_message_markdown` plus @mention highlighting: a known
/// `@Name` in plain message text renders in that member or agent
/// identity color, the way the room rendered messages before they
/// moved to Markdown. `mentions` is (name, identity color) pairs.
/// Only `Event::Text` outside links, images, and code is split, so
/// a mention inside a code fence, inline code, link text, or image
/// alt stays literal, and raw HTML from the sender still arrives
/// as escaped text, never markup.
pub fn render_message_markdown_with_mentions(
    md: &str,
    mentions: &[(String, String)],
) -> String {
    let parser = Parser::new(md);
    let mut html = String::new();
    pulldown_cmark::html::push_html(&mut html, sanitize_events(parser, true, mentions));
    html
}

/// Whether a color is a plain hex color (`#rgb` to `#rrggbbaa`).
/// Identity colors come from the store, and the mention span puts
/// the color into a `style` attribute, so anything else is not
/// emitted at all: the mention stays plain text.
fn is_hex_color(color: &str) -> bool {
    let Some(hex) = color.strip_prefix('#') else {
        return false;
    };
    matches!(hex.len(), 3 | 4 | 6 | 8) && hex.bytes().all(|b| b.is_ascii_hexdigit())
}

/// Split one plain-text run into text and colored @mention spans.
/// Longest names match first, so `@Task Agent` wins over `@Task`.
/// Matching is case-insensitive and the typed casing is kept. A
/// name immediately followed by a letter or digit is not a
/// mention (`@Aryax` is not `@Arya`), and an `@` immediately
/// preceded by a letter, digit, or underscore is not one either
/// (`email@Arya.com` is an address, not a mention). An unknown
/// name or a non-hex color stays plain text. `prev_char` is the
/// last character of the preceding text run, because the parser
/// splits runs at characters like `_` (`foo_@Arya` arrives as
/// `foo`, `_`, `@Arya`), and the boundary must see across that
/// split. It is `None` at the start and after any non-text event.
fn split_mention_text<'a>(
    text: &str,
    mentions: &[(String, String)],
    prev_char: Option<char>,
) -> Vec<Event<'a>> {
    let mut sorted: Vec<&(String, String)> = mentions
        .iter()
        .filter(|(name, color)| !name.is_empty() && is_hex_color(color))
        .collect();
    sorted.sort_by(|a, b| b.0.len().cmp(&a.0.len()));
    if sorted.is_empty() || !text.contains('@') {
        return vec![Event::Text(text.to_string().into())];
    }
    let mut out = Vec::new();
    let mut plain_start = 0usize;
    let mut pos = 0usize;
    while pos < text.len() {
        if text.as_bytes()[pos] == b'@' {
            let after = &text[pos + 1..];
            // Longest name that prefixes the text after `@`.
            let matched = sorted.iter().find(|(name, _)| {
                after
                    .get(..name.len())
                    .is_some_and(|head| head.eq_ignore_ascii_case(name))
            });
            if let Some((name, color)) = matched {
                let end = pos + 1 + name.len();
                let before_ok = text[..pos]
                    .chars()
                    .next_back()
                    .or(prev_char)
                    .is_none_or(|c| !c.is_alphanumeric() && c != '_');
                let boundary_ok = before_ok
                    && text[end..]
                        .chars()
                        .next()
                        .is_none_or(|c| !c.is_alphanumeric() && c != '_');
                if boundary_ok {
                    if plain_start < pos {
                        out.push(Event::Text(text[plain_start..pos].to_string().into()));
                    }
                    out.push(Event::InlineHtml(
                        format!(
                            "<span class=\"mention\" style=\"color: {color}; font-weight: 600\">"
                        )
                        .into(),
                    ));
                    out.push(Event::Text(text[pos..end].to_string().into()));
                    out.push(Event::InlineHtml("</span>".into()));
                    pos = end;
                    plain_start = pos;
                    continue;
                }
            }
        }
        pos += text[pos..].chars().next().map_or(1, |c| c.len_utf8());
    }
    if plain_start < text.len() {
        out.push(Event::Text(text[plain_start..].to_string().into()));
    }
    out
}

/// Whether an image destination points off this origin and would be
/// fetched automatically if emitted as an `img` tag.
fn image_is_external(dest: &str) -> bool {
    // Judge the destination the way the browser URL parser will:
    // whitespace and C0 controls are stripped, and a backslash counts
    // as a slash for special schemes, so `https:host/x.png`,
    // `https:\\host\x.png`, and `/\host/x.png` all reach an external
    // host even though none of them starts with `https://` or `//`.
    let cleaned: String = dest
        .chars()
        .filter(|c| !c.is_whitespace() && !c.is_control())
        .map(|c| if c == '\\' { '/' } else { c })
        .collect();
    let lower = cleaned.to_lowercase();
    lower.starts_with("http:") || lower.starts_with("https:") || lower.starts_with("//")
}

/// Whether a link or image destination is safe to emit. Browsers
/// strip ASCII whitespace and C0 controls from URLs before judging
/// the scheme, so those are stripped first; pulldown-cmark already
/// decodes character references in the destination, so
/// `javascript&#58;` arrives here as `javascript:`. A destination
/// with no scheme (relative URL, `#fragment`) is safe. Images may
/// additionally use `data:image/png|jpeg|gif|webp`.
fn url_is_safe(dest: &str, image: bool) -> bool {
    let cleaned: String = dest
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '\u{7f}')
        .collect();
    let lower = cleaned.to_lowercase();
    let Some(colon) = lower.find(':') else {
        return true;
    };
    let before = &lower[..colon];
    if before.contains(['/', '?', '#']) {
        return true;
    }
    match before {
        "http" | "https" | "mailto" => true,
        "data" if image => {
            let mime = &lower[colon + 1..];
            mime.starts_with("image/png")
                || mime.starts_with("image/jpeg")
                || mime.starts_with("image/gif")
                || mime.starts_with("image/webp")
        }
        _ => false,
    }
}

/// The one raw-HTML open tag the app itself generates for a wiki
/// link (`replace_wiki_links_plain`): `<a href="#" data-doc="d1"
/// class="wiki-link">`. The shape is inert by construction
/// (`href="#"`, no event handlers, `data-doc` an id), so it is the
/// only anchor allowed through. Anything else typed by a user that
/// happens to match this shape can only do what `[[Title]]` does:
/// open that document.
fn is_wiki_anchor_open(tag: &str) -> bool {
    let Some(rest) = tag.strip_prefix("<a href=\"#\" data-doc=\"") else {
        return false;
    };
    let Some(end) = rest.find('"') else {
        return false;
    };
    let id = &rest[..end];
    !id.is_empty()
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        && &rest[end..] == "\" class=\"wiki-link\">"
}

/// The dead wiki-link span the app itself generates:
/// `<span style="color: var(--muted);">`.
fn is_dead_link_open(tag: &str) -> bool {
    tag == "<span style=\"color: var(--muted);\">"
}

/// Sanitize a pulldown-cmark event stream before it is rendered to
/// HTML. Raw HTML (`Event::Html` / `InlineHtml`) is emitted as
/// `Text`, which `push_html` escapes, except the two inert shapes
/// the app generates itself for wiki links (tracked on a stack so
/// their closing tags pass too). Link and image destinations with a
/// dangerous scheme become `#`. Every other event passes through:
/// all remaining tags are generated by pulldown-cmark from Markdown
/// syntax, with attributes escaped by the renderer.
fn sanitize_events<'a>(
    events: impl Iterator<Item = Event<'a>>,
    block_external_images: bool,
    mentions: &[(String, String)],
) -> std::vec::IntoIter<Event<'a>> {
    let mut out = Vec::new();
    let mut allowed: Vec<&'static str> = Vec::new();
    // Mentions split only plain text: not inside a fenced code
    // block (its content arrives as Text) and not inside image
    // alt text. Inline code is Event::Code, never split.
    let mut code_block_depth = 0usize;
    let mut image_depth = 0usize;
    // Message context only: an external image currently rewritten as
    // a link. `image_link_needs_text` stays true until alt text
    // arrives, so an empty alt still leaves a visible link label.
    // Inside a real link the image tags are dropped instead, since
    // nested anchors are invalid; the alt text stays.
    let mut link_depth = 0usize;
    let mut image_as_link = false;
    let mut image_link_needs_text = false;
    let mut image_dropped_in_link = false;
    // Last character of the previous text run, for the mention
    // boundary check across parser-split runs. Any non-text event
    // (tag, code, break) resets it: a mention right after markup
    // starts fresh.
    let mut prev_text_char: Option<char> = None;
    for event in events {
        if !matches!(event, Event::Text(_)) {
            prev_text_char = None;
        }
        match event {
            Event::Html(html) | Event::InlineHtml(html) => {
                let tag = html.trim();
                // A closing tag for the wiki shape currently open.
                let closing = match tag {
                    "</a>" => Some("a"),
                    "</span>" => Some("span"),
                    _ => None,
                };
                if closing.is_some_and(|name| allowed.last() == Some(&name)) {
                    allowed.pop();
                    out.push(Event::InlineHtml(html));
                } else if is_wiki_anchor_open(tag) {
                    allowed.push("a");
                    out.push(Event::InlineHtml(html));
                } else if is_dead_link_open(tag) {
                    allowed.push("span");
                    out.push(Event::InlineHtml(html));
                } else {
                    out.push(Event::Text(html));
                }
            }
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                title,
                id,
            }) => {
                link_depth += 1;
                let dest_url = if url_is_safe(&dest_url, false) {
                    dest_url
                } else {
                    "#".into()
                };
                out.push(Event::Start(Tag::Link {
                    link_type,
                    dest_url,
                    title,
                    id,
                }));
            }
            Event::End(TagEnd::Link) => {
                link_depth = link_depth.saturating_sub(1);
                out.push(event);
            }
            Event::Start(Tag::CodeBlock(_)) => {
                code_block_depth += 1;
                out.push(event);
            }
            Event::End(TagEnd::CodeBlock) => {
                code_block_depth = code_block_depth.saturating_sub(1);
                out.push(event);
            }
            Event::Start(Tag::Image {
                link_type,
                dest_url,
                title,
                id,
            }) => {
                image_depth += 1;
                if block_external_images && image_is_external(&dest_url) {
                    if link_depth > 0 {
                        image_dropped_in_link = true;
                    } else {
                        image_as_link = true;
                        image_link_needs_text = true;
                        out.push(Event::Start(Tag::Link {
                            link_type,
                            dest_url,
                            title,
                            id,
                        }));
                    }
                } else {
                    let dest_url = if url_is_safe(&dest_url, true) {
                        dest_url
                    } else {
                        "#".into()
                    };
                    out.push(Event::Start(Tag::Image {
                        link_type,
                        dest_url,
                        title,
                        id,
                    }));
                }
            }
            Event::End(TagEnd::Image) => {
                image_depth = image_depth.saturating_sub(1);
                if image_dropped_in_link {
                    image_dropped_in_link = false;
                } else if image_as_link {
                    image_as_link = false;
                    if image_link_needs_text {
                        image_link_needs_text = false;
                        out.push(Event::Text("Image".into()));
                    }
                    out.push(Event::End(TagEnd::Link));
                } else {
                    out.push(event);
                }
            }
            Event::Text(text) => {
                if image_as_link {
                    image_link_needs_text = false;
                }
                if !mentions.is_empty()
                    && link_depth == 0
                    && image_depth == 0
                    && code_block_depth == 0
                {
                    out.extend(split_mention_text(&text, mentions, prev_text_char));
                } else {
                    out.push(Event::Text(text.clone()));
                }
                prev_text_char = text.chars().next_back();
            }
            Event::Code(_) => {
                if image_as_link {
                    image_link_needs_text = false;
                }
                out.push(event);
            }
            Event::Start(Tag::HtmlBlock) | Event::End(TagEnd::HtmlBlock) => {
                // The block wrapper emits nothing; its content
                // arrives as Html events, handled above.
            }
            other => out.push(other),
        }
    }
    out.into_iter()
}

/// Escape text for insertion into raw HTML.
fn escape_html(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(c),
        }
    }
    out
}

/// Replace `[[Title]]` wiki links in a Markdown body with HTML. A link
/// whose title matches a document renders as an anchor carrying the
/// target id in `data-doc`; a link with no matching document renders as
/// plain muted text marked "belum ada". Dead links never create
/// documents (IPD open question 15).
/// Replace `[[Title]]` in one plain-text segment (no code spans).
fn replace_wiki_links_plain(body: &str, docs: &[Document]) -> String {
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    while let Some(start) = rest.find("[[") {
        let after = &rest[start + 2..];
        match after.find("]]") {
            Some(end) => {
                let title = after[..end].trim();
                out.push_str(&rest[..start]);
                match docs.iter().find(|d| d.title == title) {
                    Some(doc) => {
                        out.push_str(&format!(
                            "<a href=\"#\" data-doc=\"{}\" class=\"wiki-link\">{}</a>",
                            doc.id,
                            escape_html(title)
                        ));
                    }
                    None => {
                        out.push_str(&format!(
                            "<span style=\"color: var(--muted);\">{}</span>",
                            escape_html(&format!("{title} (belum ada)"))
                        ));
                    }
                }
                rest = &after[end + 2..];
            }
            None => break,
        }
    }
    out.push_str(rest);
    out
}

/// Replace `[[Title]]` wiki links in a Markdown body, skipping
/// fenced code blocks and inline code spans: `[[...]]` inside
/// code is literal text, never a link (Phase 10 fix).
fn replace_wiki_links(body: &str, docs: &[Document]) -> String {
    let mut out = String::with_capacity(body.len());
    let mut in_fence = false;
    for line in body.split_inclusive('\n') {
        if line.trim_start().starts_with("```") {
            in_fence = !in_fence;
            out.push_str(line);
            continue;
        }
        if in_fence {
            out.push_str(line);
            continue;
        }
        // Inline code: walk the line, linkifying only the spans
        // outside backticks. An unclosed backtick is literal text
        // in Markdown, so its remainder is linkified as plain text.
        let mut in_code = false;
        let mut segment = String::new();
        for ch in line.chars() {
            if ch == '`' {
                if in_code {
                    out.push_str(&segment);
                    out.push('`');
                } else {
                    out.push_str(&replace_wiki_links_plain(&segment, docs));
                    out.push('`');
                }
                segment.clear();
                in_code = !in_code;
            } else {
                segment.push(ch);
            }
        }
        // The last segment: plain when the code span never
        // closed, code-verbatim otherwise. Both go through the
        // same plain replacer here because an unclosed backtick
        // is literal text in Markdown.
        out.push_str(&replace_wiki_links_plain(&segment, docs));
    }
    out
}

/// Headings (level 1-3) in a Markdown body, in order, with plain text.
pub(crate) fn extract_headings(body: &str) -> Vec<(u8, String)> {
    let parser = Parser::new(body);
    let mut headings = Vec::new();
    let mut current: Option<(u8, String)> = None;
    for event in parser {
        match event {
            Event::Start(Tag::Heading { level, .. }) => {
                let n = level as u8;
                if (1..=3).contains(&n) {
                    current = Some((n, String::new()));
                }
            }
            Event::End(TagEnd::Heading(_)) => {
                if let Some(heading) = current.take() {
                    headings.push(heading);
                }
            }
            Event::Text(text) | Event::Code(text) => {
                if let Some((_, ref mut buf)) = current {
                    buf.push_str(&text);
                }
            }
            _ => {}
        }
    }
    headings
}

/// Render a Markdown body to HTML: wiki links resolved, headings given
/// `toc-{i}` ids for the table of contents. Returns the HTML and the
/// headings in document order.
pub fn render_markdown_with_links(body: &str, docs: &[Document]) -> (String, Vec<(u8, String)>) {
    let headings = extract_headings(body);
    let with_links = replace_wiki_links(body, docs);
    let parser = Parser::new(&with_links);
    let mut html = String::new();
    pulldown_cmark::html::push_html(&mut html, sanitize_events(parser, false, &[]));
    let mut cursor = 0;
    for (i, (level, _)) in headings.iter().enumerate() {
        let needle = format!("<h{level}>");
        if let Some(pos) = html[cursor..].find(&needle) {
            let at = cursor + pos;
            html.replace_range(
                at..at + needle.len(),
                &format!("<h{level} id=\"toc-{i}\">"),
            );
            cursor = at + 1;
        }
    }
    (html, headings)
}

#[cfg(test)]
mod tests {
    use super::*;
    use paws_core::Document;

    fn doc(title: &str) -> Document {
        Document {
            id: "d1".to_string(),
            project_id: "p1".to_string(),
            title: title.to_string(),
            owner: "Arya".to_string(),
            body: String::new(),
            status: "Draf".to_string(),
            tag: "Catatan".to_string(),
            updated: "baru saja".to_string(),
        }
    }

    #[test]
    fn wiki_links_skip_code_blocks_and_inline_code() {
        let docs = vec![doc("Arsitektur Paws")];
        let body = "Lihat [[Arsitektur Paws]].
```
[[Arsitektur Paws]] di blok kode
```
Dan `[[Arsitektur Paws]]` inline.
";
        let (html, _) = render_markdown_with_links(body, &docs);
        // Exactly one link: the plain-text mention. The fenced and
        // inline mentions stay literal text.
        assert_eq!(html.matches("data-doc=").count(), 1, "{html}");
        assert!(html.contains("[[Arsitektur Paws]] di blok kode"));
        assert!(html.contains("<code>[[Arsitektur Paws]]</code>"));
    }

    #[test]
    fn raw_html_is_escaped_not_executed() {
        let html = render_markdown_simple(
            "<script>alert(1)</script>\n\n<img src=\"x\" onerror=\"alert(1)\">",
        );
        // No executable markup: the payload survives only as visible
        // escaped text, which the browser never parses as HTML. (The
        // escaped text still contains the substring `onerror=`, so
        // the check is for a real tag, not the word.)
        assert!(!html.contains("<script"), "{html}");
        assert!(!html.contains("<img"), "{html}");
        assert!(html.contains("&lt;script&gt;"), "{html}");
        assert!(html.contains("&lt;img"), "{html}");
    }

    #[test]
    fn javascript_link_is_neutralised() {
        let html = render_markdown_simple("[klik](javascript:alert(1))");
        assert!(!html.contains("javascript:"), "{html}");
        assert!(html.contains("klik"), "{html}");
    }

    #[test]
    fn javascript_link_case_and_entity_tricks_are_neutralised() {
        let html = render_markdown_simple("[a](JaVaScRiPt:alert(1)) [b](javascript&#58;alert(1))");
        assert!(!html.to_lowercase().contains("javascript:"), "{html}");
    }

    #[test]
    fn autolink_and_data_image_tricks_are_neutralised() {
        let html = render_markdown_simple("<javascript:alert(1)> ![x](data:text/html,<script>)");
        // Destinations are rewritten to `#`; the link text stays
        // visible, which is harmless.
        assert!(!html.contains("href=\"javascript:"), "{html}");
        assert!(!html.contains("src=\"data:"), "{html}");
        assert!(!html.contains("<script"), "{html}");
        assert!(html.contains("href=\"#\""), "{html}");
        assert!(html.contains("src=\"#\""), "{html}");
    }

    #[test]
    fn legit_markdown_still_renders() {
        let html = render_markdown_simple(
            "**tebal** dan [tautan](https://example.com) dan ![alt](https://example.com/i.png)",
        );
        assert!(html.contains("<strong>tebal</strong>"), "{html}");
        assert!(html.contains("href=\"https://example.com\""), "{html}");
        assert!(html.contains("src=\"https://example.com/i.png\""), "{html}");
    }

    #[test]
    fn message_markdown_renders_and_raw_html_stays_text() {
        // Audit p38 H8: agent messages showed literal ** markers
        // because the room rendered plain text. The room now uses
        // this renderer, so bold must render and raw HTML must
        // stay escaped text.
        let html = render_markdown_simple("**Never-list** and <b>raw</b>");
        assert!(html.contains("<strong>Never-list</strong>"), "{html}");
        assert!(!html.contains("<b>raw</b>"), "{html}");
        assert!(html.contains("&lt;b&gt;"), "{html}");
    }

    #[test]
    fn message_external_image_becomes_link_not_loaded_img() {
        // Nit review PR #40: opening a channel must not fetch a
        // sender-chosen external image. It renders as a link with
        // the alt text instead of an img tag the browser loads.
        let html = render_message_markdown(
            "**bold** ![tracker](https://evil.example/pixel.png) and ![](//evil.example/x.png)",
        );
        assert!(!html.contains("<img"), "{html}");
        assert!(html.contains("<strong>bold</strong>"), "{html}");
        assert!(
            html.contains("<a href=\"https://evil.example/pixel.png\">tracker</a>"),
            "{html}"
        );
        // Empty alt still leaves a visible link label.
        assert!(
            html.contains("<a href=\"//evil.example/x.png\">Image</a>"),
            "{html}"
        );
        // Raw HTML in a message stays escaped text, never markup.
        let html = render_message_markdown("<img src=\"https://evil.example/p.png\">");
        assert!(!html.contains("<img"), "{html}");
        assert!(html.contains("&lt;img"), "{html}");
        // Same-origin relative images are not external and render.
        let html = render_message_markdown("![logo](/logo.png)");
        assert!(html.contains("<img src=\"/logo.png\""), "{html}");
        // Browser URL parsing treats a special scheme without slashes
        // and backslash separators as an external host too, so those
        // forms must not slip through as a loaded img either.
        for md in [
            "![x](https:evil.example/x.png)",
            "![x](https:\\\\evil.example\\\\x.png)",
            "![x](/\\evil.example/x.png)",
        ] {
            let html = render_message_markdown(md);
            assert!(!html.contains("<img"), "{md} -> {html}");
        }
    }

    #[test]
    fn wiki_link_survives_sanitizer_and_script_does_not() {
        let docs = vec![doc("Arsitektur Paws")];
        let body = "Lihat [[Arsitektur Paws]] dan <script>alert(1)</script>.";
        let (html, _) = render_markdown_with_links(body, &docs);
        assert_eq!(html.matches("data-doc=").count(), 1, "{html}");
        assert!(html.contains("class=\"wiki-link\""), "{html}");
        assert!(!html.contains("<script"), "{html}");
    }

    #[test]
    fn dead_wiki_link_span_survives_sanitizer() {
        let docs = vec![doc("Arsitektur Paws")];
        let body = "Lihat [[Dokumen Hilang]].";
        let (html, _) = render_markdown_with_links(body, &docs);
        assert!(html.contains("(belum ada)"), "{html}");
        assert!(!html.contains("&lt;span"), "{html}");
    }

    fn mentions() -> Vec<(String, String)> {
        vec![
            ("Arya".to_string(), "#B45309".to_string()),
            ("Task".to_string(), "#15803D".to_string()),
            ("Task Agent".to_string(), "#1D4ED8".to_string()),
        ]
    }

    #[test]
    fn known_mention_gets_identity_color_span() {
        // Nit review PR #40: the Markdown move dropped the room
        // @mention highlight. Known names render colored again,
        // longest name first, typed casing kept; unknown names and
        // a name glued to more letters stay plain.
        let html = render_message_markdown_with_mentions(
            "Halo @Arya dan @task agent, cc @Unknown dan @Aryax. **@Arya**",
            &mentions(),
        );
        assert!(
            html.contains(
                "<span class=\"mention\" style=\"color: #B45309; font-weight: 600\">@Arya</span>"
            ),
            "{html}"
        );
        assert!(
            html.contains("color: #1D4ED8; font-weight: 600\">@task agent</span>"),
            "{html}"
        );
        assert!(!html.contains("color: #15803D"), "{html}");
        assert!(html.contains("@Unknown"), "{html}");
        assert!(html.contains("@Aryax"), "{html}");
        assert_eq!(html.matches("class=\"mention\"").count(), 3, "{html}");
        // Bold mention still highlights inside the strong tag.
        assert!(html.contains("<strong><span class=\"mention\""), "{html}");
    }

    #[test]
    fn mention_needs_a_boundary_before_the_at_sign() {
        // Nit review PR #40: an `@` glued to a word character is
        // part of that word, not a mention. An email address whose
        // domain matches a known name stays plain text.
        let html =
            render_message_markdown_with_mentions("email@Arya.com foo_@Arya 1@Arya", &mentions());
        assert!(!html.contains("class=\"mention\""), "{html}");
        assert!(html.contains("email@Arya.com"), "{html}");
        // Start of text and a non-word character before `@` are
        // still mentions.
        let html = render_message_markdown_with_mentions("@Arya (@Arya)", &mentions());
        assert_eq!(html.matches("class=\"mention\"").count(), 2, "{html}");
    }

    #[test]
    fn mention_highlight_keeps_raw_html_as_text() {
        let html = render_message_markdown_with_mentions(
            "<b>@Arya</b> <script>alert(1)</script>",
            &mentions(),
        );
        assert!(!html.contains("<b>"), "{html}");
        assert!(!html.contains("<script"), "{html}");
        assert!(html.contains("&lt;b&gt;"), "{html}");
        assert_eq!(html.matches("class=\"mention\"").count(), 1, "{html}");
    }

    #[test]
    fn mention_highlight_keeps_external_image_as_link() {
        // No regression of the tracking-pixel fix: the external
        // image still becomes a link, and a mention in its alt
        // text stays literal inside that link.
        let html = render_message_markdown_with_mentions(
            "![@Arya tracker](https://evil.example/pixel.png) halo @Arya",
            &mentions(),
        );
        assert!(!html.contains("<img"), "{html}");
        assert!(
            html.contains("<a href=\"https://evil.example/pixel.png\">@Arya tracker</a>"),
            "{html}"
        );
        assert_eq!(html.matches("class=\"mention\"").count(), 1, "{html}");
    }

    #[test]
    fn mention_in_code_stays_literal() {
        let html = render_message_markdown_with_mentions(
            "Halo @Arya.\n\n```\n@Arya di blok kode\n```\n\nDan `@Arya` inline.",
            &mentions(),
        );
        assert_eq!(html.matches("class=\"mention\"").count(), 1, "{html}");
        assert!(html.contains("@Arya di blok kode"), "{html}");
        assert!(html.contains("<code>@Arya</code>"), "{html}");
    }

    #[test]
    fn mention_in_link_text_and_bad_color_stay_plain() {
        let html = render_message_markdown_with_mentions(
            "[@Arya](https://example.com) [@Arya](javascript:alert(1))",
            &mentions(),
        );
        assert!(!html.contains("class=\"mention\""), "{html}");
        assert!(!html.contains("javascript:"), "{html}");
        // A color that is not plain hex never reaches the style
        // attribute; the mention renders as plain text.
        let bad = vec![(
            "Arya".to_string(),
            "red\"><script>alert(1)</script>".to_string(),
        )];
        let html = render_message_markdown_with_mentions("Halo @Arya", &bad);
        assert!(!html.contains("<span"), "{html}");
        assert!(!html.contains("<script"), "{html}");
        assert!(html.contains("Halo @Arya"), "{html}");
    }
}
