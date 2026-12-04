use syswatch_core::sessions::{Guess, Query, Session};
use zgui::prelude::*;

pub fn view(query: Memo<Option<Query>>, synthetic: bool) -> impl IntoView {
    view! {
        for request in move || query.get(), key=|query: &Query| query.clone() {
            {results(request, synthetic)}
        }
    }
}

fn results(query: Query, synthetic: bool) -> impl IntoView {
    let result = RwSignal::new_local(None::<Result<Vec<Session>, ()>>);
    let (sender, receiver) = async_channel::bounded(1);
    let task = spawn_local(async move {
        if let Ok(answer) = receiver.recv().await {
            result.set(Some(answer));
        }
    });
    zgui::reactive::on_cleanup_local(move || task.cancel());
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(150));
        if sender.is_closed() {
            return;
        }
        let found = if synthetic {
            Ok(query.answered(crate::demo_sessions::sessions))
        } else {
            query.read().map_err(|_| ())
        };
        let _ = sender.send_blocking(found);
    });
    let clipboard = StoredValue::new_local(use_clipboard());
    view! {column(class="details-content") {
        text(class="title") {"Sessions"}
        text(class="muted") {{move ||result.with(|r|match r {
            None=>"Looking up sessions…",Some(Err(()))=>"Could not read local agent sessions",
            Some(Ok(list)) if list.is_empty()=>"No live sessions matched",_=>""
        })}}
        for session in move || result.with(|r|r.as_ref().and_then(|r|r.as_ref().ok()).cloned().unwrap_or_default()),key=|s:&Session|s.id.clone() {
            {session_row(session,clipboard)}
        }
    }}
}

fn session_row(
    session: Session,
    clipboard: StoredValue<Clipboards, LocalStorage>,
) -> impl IntoView {
    let id = session.id;
    let copy = id.clone();
    let state = match session.state.as_str() {
        "working" => "Working",
        "waiting" => "Waiting",
        "idle" => "Idle",
        _ => "",
    };
    let guessed=session.guess.map(|g|match g {Guess::Logged=>"The app server logged this thread since it started. It may have finished.",Guess::Unfinished=>"The subagent recently wrote a transcript without a final answer. It may have been interrupted."});
    view! {column {
        text(class="ellipsis") {{session.name}}
        row(class="fact"){text(class="fact-value ellipsis") {{id}} control(class="button",on:click=move |_|clipboard.get_value().set_text(ClipboardKind::Standard,copy.clone())) {"Copy"}}
        text(class="muted") {{state}}
        {guessed.map(|why|view!{row{text(class="muted"){"Guessed"} {crate::processes::info(why)}}})}
    }}
}
