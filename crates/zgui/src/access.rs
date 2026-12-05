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
    let name = model.selected_host.with_untracked(|host| {
        host.as_ref()
            .map(|h| h.name.clone())
            .unwrap_or_else(|| "host".into())
    });
    let words = question.text.to_lowercase();
    let (title, agree) = match (question.confirm, words.as_str()) {
        (true, text) if text.contains("authenticity") => {
            (format!("Trust {name}?"), "Trust and Connect")
        }
        (true, _) => (format!("Allow this for {name}?"), "Allow"),
        (false, text) if text.contains("passphrase") => {
            (format!("Unlock a key for {name}"), "Unlock")
        }
        (false, text) if text.contains("password") => (format!("Password for {name}"), "Connect"),
        _ => (format!("{name} asks"), "Continue"),
    };
    let secret = RwSignal::new_local(String::new());
    let answer = move |value: Option<String>| {
        let prompt = model.prompt.try_update(Option::take).flatten();
        if let (Some(prompt), Some(value)) = (prompt, value) {
            prompt.answer(value);
        }
        secret.set(String::new());
    };
    view! {Dialog(default_open=true,on_open_change=zgui::reactive::UnsyncCallback::new(move |open:bool|if !open {answer(None)})) {
        DialogContent(class="syswatch-dialog",dismiss_control=false) {column(class="settings-panel",class:dark=move ||model.dark(),class:light=move ||model.light()) {
            text(class="title") {{title.clone()}}
            text {{question.text.clone()}}
            if move || !question.confirm {Input(value=secret,secure=true,label="SSH response")}
            row(class="toolbar") {spacer()
                control(class="button",on:click=move |_|answer(None)) {"Cancel"}
                control(class="button",on:click=move |_|answer(Some(if question.confirm {"yes".into()}else{secret.get_untracked()}))) {{agree}}
            }
        }}
    }}
}

pub fn connection_panel(model: Model) -> impl IntoView {
    use syswatch_core::remote::Status;
    let description = Memo::new(move |_| {
        if model.page.get() == crate::Page::Fleet {
            return None;
        }
        let host = model.selected_host.get()?;
        let sampled = model.monitor.with(|m| m.host().is_some());
        let state = model.remote_status.get()?;
        let ended = matches!(state, Status::Ended(_));
        let name = host.name;
        let message = match state {
            Status::Ended(reason) if sampled => {
                format!("Not connected to {name}, showing its last readings · {reason}")
            }
            Status::Ended(reason) => format!("Not connected to {name} · {reason}"),
            Status::Connecting => format!("Connecting to {name}…"),
            Status::Installing => format!("Installing SysWatch on {name}…"),
            Status::Live(_) if !sampled => format!("Measuring {name}…"),
            Status::Live(_) => return None,
        };
        Some((sampled, ended, message))
    });
    view! {if move ||description.with(Option::is_some) {
        column(class="connection-state",class:banner=move ||description.with(|d|d.as_ref().is_some_and(|v|v.0))) {
            text {{move ||description.with(|d|d.as_ref().map(|v|v.2.clone()).unwrap_or_default())}}
            row(class="toolbar") {
                if move ||description.with(|d|d.as_ref().is_some_and(|v|v.1)) {
                    control(class="button",on:click=move |_|model.switch(None)) {"This Computer"}
                    control(class="button active",on:click=move |_|model.switch(model.selected_host.get_untracked())) {"Connect"}
                } else {
                    control(class="button",on:click=move |_|model.disconnect()) {"Cancel"}
                }
            }
        }
    }}
}
