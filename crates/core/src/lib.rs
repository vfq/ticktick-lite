//! Toktok 核心库：领域模型、纯业务规则与 JSON 导出结构。
//!
//! 本 crate **不依赖 gpui、不依赖数据库驱动、不做 IO**：
//! - 持久化在 `crates/store`（toasty ORM）
//! - 界面在 `crates/app`（gpui）
//!
//! 因此这里的逻辑可以毫秒级单测，也能被任意前端复用。

pub mod dock;
pub mod error;
pub mod export;
pub mod model;
pub mod plugin;
pub mod repeat;
pub mod settings;

pub use error::{Error, Result};
pub use model::{PomodoroKind, PomodoroSession, Priority, Tag, Task, TaskStatus, Vault};
pub use plugin::Plugin;
pub use settings::{AppSettings, PomodoroConfig, ThemeChoice};
