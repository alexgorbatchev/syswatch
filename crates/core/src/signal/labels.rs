use super::Signal;

/// What a signal is called.
pub struct Words {
    /// On its item, and on its button unless the question names the signal.
    pub label: &'static str,
    /// What it means, and what programs usually do on it.
    pub meaning: &'static str,
    /// Before the processes, in a question.
    pub asking: &'static str,
    /// After them, saying what would happen.
    pub effect: &'static str,
    /// Once it was sent, with their count for `{}`.
    pub sent: &'static str,
}

/// What is said of `signal`, but for its name.
pub fn words(signal: Signal) -> Words {
    let (label, meaning, asking, effect, sent) = match signal {
        Signal::Terminate => (
            "Terminate",
            "Asks a process to exit. Most programs clean up first, though unsaved work \
             may be lost.",
            "Terminate",
            "will be asked to exit. Unsaved work may be lost.",
            "Asked {} to exit",
        ),
        Signal::Kill => (
            "Force Quit",
            "Ends a process at once, without saving anything. No program can catch or \
             ignore it.",
            "Force quit",
            "will end at once, without saving anything.",
            "Ended {}",
        ),
        Signal::Interrupt => (
            "Interrupt",
            "Interrupts a process, as Ctrl-C does in a terminal. Most programs exit.",
            "Interrupt",
            "will be interrupted, as by Ctrl-C. Most programs exit.",
            "Sent SIGINT to {}",
        ),
        Signal::HangUp => (
            "Hang Up",
            "Tells a process that its terminal closed. Many services reload their \
             configuration, and most other programs exit.",
            "Send SIGHUP to",
            "will be told that the terminal closed. Many services reload their \
             configuration. Other programs exit.",
            "Sent SIGHUP to {}",
        ),
        Signal::Quit => (
            "Quit with Core Dump",
            "Asks a process to quit, as Ctrl-\\ does in a terminal. Most programs end \
             without saving anything, and may leave a core dump.",
            "Send SIGQUIT to",
            "will end without saving anything, and may leave a core dump.",
            "Sent SIGQUIT to {}",
        ),
        Signal::Abort => (
            "Abort",
            "Ends a process as if it had crashed. Most programs save nothing, and may \
             leave a core dump.",
            "Abort",
            "will end as if it had crashed, and may leave a core dump.",
            "Sent SIGABRT to {}",
        ),
        Signal::Pause => (
            "Pause",
            "Halts a process until it is resumed, and it answers nothing meanwhile. No \
             program can catch or ignore it.",
            "Pause",
            "will halt until resumed, and answer nothing meanwhile.",
            "Paused {}",
        ),
        Signal::Resume => (
            "Resume",
            "Lets a paused process go on where it halted. Most programs that are not \
             paused take no notice.",
            "Resume",
            "will go on after being paused.",
            "Resumed {}",
        ),
        Signal::User1 => (
            "User Signal 1",
            "Does what a program has this signal for, such as opening its logs anew. \
             A program that has nothing for it ends.",
            "Send SIGUSR1 to",
            "will do what the program has this signal for. One that has nothing for it ends.",
            "Sent SIGUSR1 to {}",
        ),
        Signal::User2 => (
            "User Signal 2",
            "Does what a program has this second signal of its own for. A program that \
             has nothing for it ends.",
            "Send SIGUSR2 to",
            "will do what the program has this signal for. One that has nothing for it ends.",
            "Sent SIGUSR2 to {}",
        ),
    };
    Words {
        label,
        meaning,
        asking,
        effect,
        sent,
    }
}

/// What can be sent, in runs of what belongs together.
pub const OFFERED: [&[Signal]; 4] = [
    &[Signal::Terminate, Signal::Kill],
    &[
        Signal::Interrupt,
        Signal::HangUp,
        Signal::Quit,
        Signal::Abort,
    ],
    &[Signal::Pause, Signal::Resume],
    &[Signal::User1, Signal::User2],
];
