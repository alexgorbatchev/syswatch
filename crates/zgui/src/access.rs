use crate::Model;
use std::path::PathBuf;
use syswatch_core::remote::{askpass, Helpers, Ssh};
use zgui::prelude::*;
use zgui_ui::prelude::{DialogContentProps, DialogProps, InputProps};

pub fn ssh() -> Ssh {
    let program = std::env::current_exe().ok();
    Ssh {
        program: "ssh".into(),
        helpers: program.as_deref().map(Helpers::with).unwrap_or_default(),
        askpass: program,
        tick_ms: 1000,
    }
}

pub fn answer_ssh() -> Option<std::io::Result<bool>> {
    let path = std::env::var_os(askpass::SOCKET).map(PathBuf::from);
    askpass::run(
        path.as_deref(),
        std::env::args_os()
            .nth(1)
            .as_deref()
            .and_then(|s| s.to_str()),
        std::env::var("SSH_ASKPASS_PROMPT").ok().as_deref(),
        &mut std::io::stdout(),
    )
}

pub fn prompt(model: Model) -> impl IntoView {
    view! {if move ||model.prompt.with(Option::is_some) { {question(model)} }}
}

fn question(model: Model) -> impl IntoView {
    let question = model
        .prompt
        .with_untracked(|p| p.as_ref().map(|p| p.question.clone()))
        .unwrap();
    let secret = RwSignal::new_local(String::new());
    let answer = move |value: Option<String>| {
        let prompt = model.prompt.try_update(Option::take).flatten();
        if let (Some(prompt), Some(value)) = (prompt, value) {
            prompt.answer(value);
        }
        secret.set(String::new());
    };
    view! {Dialog(default_open=true,on_open_change=zgui::reactive::UnsyncCallback::new(move |open:bool|if !open {answer(None)})) {
        DialogContent(class="syswatch-dialog",dismiss_control=false) {column(class="settings-panel",class:dark=move ||model.settings.with(|s|s.theme==syswatch_core::config::ThemePreference::Dark)) {
            text(class="title") {"SSH authentication"}
            text {{question.text.clone()}}
            if move || !question.confirm {Input(value=secret,secure=true,label="SSH response")}
            row(class="toolbar") {spacer()
                control(class="button",on:click=move |_|answer(None)) {"Cancel"}
                control(class="button",on:click=move |_|answer(Some(if question.confirm {"yes".into()}else{secret.get_untracked()}))) {{if question.confirm {"Yes"}else{"Continue"}}}
            }
        }}
    }}
}
