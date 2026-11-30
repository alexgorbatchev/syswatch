use std::process::ExitCode;

use syswatch_profile::report::{over, table, Slowness};
use syswatch_profile::work::{all, Size};

/// Other programs share caches and cores with this one, which makes all work look slow
/// while they are busy. Work that is too slow stays so in each of these.
const ATTEMPTS: usize = 3;

fn main() -> anyhow::Result<ExitCode> {
    let platform = gpui_platform::current_platform(true);
    for _ in 0..ATTEMPTS {
        let before = Slowness::measure();
        let rows = all(Size::FULL, platform.text_system())?;
        let slowness = before.least(Slowness::measure());
        println!("{}", table(&rows, slowness));
        let over = over(&rows, slowness);
        if over.is_empty() {
            return Ok(ExitCode::SUCCESS);
        }
        for one in &over {
            eprintln!("over budget: {one}");
        }
    }
    Ok(ExitCode::FAILURE)
}
