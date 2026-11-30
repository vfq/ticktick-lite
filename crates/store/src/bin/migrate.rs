//! 迁移生成 CLI。
//!
//! toasty 无法预置现成的 CLI（它需要访问本 crate 的模型类型才能算出 schema），
//! 所以这里自带一个薄壳。**只在开发时用**，不随应用发布：
//!
//! ```bash
//! cd crates/store
//! cargo run --bin migrate -- migration generate --name init
//! cargo run --bin migrate -- migration apply
//! ```

use toasty_cli::{Config, ToastyCli};

use toktok_store::connect_for_cli;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let config = Config::load()?;
    // 迁移命令只关心 schema，不关心数据；用内存库避免误触真实数据文件
    let db = connect_for_cli("sqlite::memory:").await?;
    let cli = ToastyCli::with_config(db, config);
    cli.parse_and_run().await?;
    Ok(())
}
