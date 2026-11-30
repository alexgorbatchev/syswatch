use std::process::ExitCode;

use syswatch_profile::report::{over, table};
use syswatch_profile::work::{all, Size};

fn main() -> anyhow::Result<ExitCode> {
    let platform = gpui_platform::current_platform(true);
    let rows = all(Size::FULL, platform.text_system())?;
    println!("{}", table(&rows));
    let over = over(&rows);
    for one in &over {
        eprintln!("over budget: {one}");
    }
    Ok(match over.is_empty() {
        true => ExitCode::SUCCESS,
        false => ExitCode::FAILURE,
    })
}
