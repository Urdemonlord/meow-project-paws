use pulldown_cmark::{Event, Parser, Tag, TagEnd};
use paws_core::Document;

/// Renders Markdown to HTML with pulldown-cmark.
pub fn render_markdown_simple(md: &str) -> String {
    let parser = Parser::new(md);
    let mut html = String::new();
    pulldown_cmark::html::push_html(&mut html, parser);
    html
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
    pulldown_cmark::html::push_html(&mut html, parser);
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
}
