use std::process::ExitCode;

use syswatch_profile::report::{over, table, Slowness};
use syswatch_profile::work::{all, Size};

fn main() -> anyhow::Result<ExitCode> {
    let before = Slowness::measure();
    let platform = gpui_platform::current_platform(true);
    let rows = all(Size::FULL, platform.text_system())?;
    let slowness = before.least(Slowness::measure());
    println!("{}", table(&rows, slowness));
    let over = over(&rows, slowness);
    for one in &over {
        eprintln!("over budget: {one}");
    }
    Ok(match over.is_empty() {
        true => ExitCode::SUCCESS,
        false => ExitCode::FAILURE,
    })
}
