//! Extra workbenches, modal dialogs, and top-level overlays:
//! - `office_and_plugins`: Office Studio Hub, Plugins/Skills, SSH Server Modal
//! - `modal_settings`: SettingsModal (Appearance, Models, Advanced, About)
//! - `modal_dialogs`: History, Workspace, ShellSetup modals
//! - `overlays`: Confirm dialog, Toasts, Image Lightbox

mod diagnostics_view;
mod modal_dialogs;
mod modal_import;
mod modal_settings;
mod settings_model_directory;
pub(crate) mod settings_special_models;
mod settings_update;
mod settings_vendors;
mod skills_hub;
mod skills_hub_drawer;
mod office_and_plugins;
mod overlays;
mod usage_charts;
mod usage_view;

pub use modal_dialogs::view_modal_overlay;
pub use office_and_plugins::{view_skills, view_ssh_server_modal_overlay};
pub use overlays::{view_confirm_overlay, view_image_lightbox_overlay, view_toasts};
pub use settings_update::view_dock_update_control;
