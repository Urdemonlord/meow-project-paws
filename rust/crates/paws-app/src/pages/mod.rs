mod agent_profile;
mod agents;
mod approvals;
mod board;
mod channel;
mod connections;
mod dashboard;
mod delegate;
mod mail;
mod notes;
mod notfound;
mod project;
mod projects;
mod room;
mod routines;
mod settings;
mod skills;
mod slack;
mod social;
mod tasks;
mod thread_diff;
mod transfers;

pub use agent_profile::AgentProfilePage;
pub use agents::AgentsPage;
pub use approvals::ApprovalsPage;
pub use board::BoardPage;
pub use channel::ChannelPage;
pub use connections::{ConnectionsPage, NewConnectionPage};
pub use dashboard::Dashboard;
pub use delegate::DelegatePage;
pub use mail::MailPage;
pub use notes::NotesPage;
pub use notfound::NotFound;
pub use project::ProjectPage;
pub use projects::{
    ArchivedProjectsPage, BoardRedirectPage, DocumentsPage, NotificationsPage, ProjectsPage,
    RepositoryPage,
};
pub use room::RoomPage;
pub use routines::RoutinesPage;
pub use settings::SettingsPage;
pub use skills::SkillsPage;
pub use slack::{MajelisPage, SlackShellPage};
pub use social::SocialPage;
pub use tasks::TasksPage;
pub use thread_diff::ThreadDiffPage;
pub use transfers::TransfersPage;
