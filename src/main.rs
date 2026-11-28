#![forbid(unsafe_code)]
mod backend;
mod documents;
#[cfg(feature = "live")]
mod live;
mod memory;
#[cfg(any(test, feature = "live"))]
mod stream_protocol;

use backend::Backend;
use documents::Shelf;
use memory::Memory;
use std::io::{self, BufRead, IsTerminal, Read, Write};
use tokio::sync::mpsc;

const HELP: &str = "Try this synthetic rehearsal walk-through:
  Remember the stage color is amber
  What did I ask you to remember?
  /allow docs
  When was the rehearsal?
  Compare those accounts
  /source notice.md:2
  /deny docs
Other controls: /find WORDS, /recall, /last, /live MESSAGE, /send, /cancel, /quit.
Ctrl-C interrupts a stream. Completed turns are saved in local SQLite.";
const LIMIT: u64 = 4096;

enum Input {
    Line(String),
    Invalid,
}

fn input() -> mpsc::Receiver<Input> {
    let (tx, rx) = mpsc::channel(1);
    std::thread::spawn(move || {
        let mut reader = io::stdin().lock();
        loop {
            let mut bytes = Vec::new();
            match (&mut reader).take(LIMIT + 1).read_until(b'\n', &mut bytes) {
                Err(_) | Ok(0) => break,
                Ok(_) => {}
            }
            let msg = if bytes.len() as u64 > LIMIT {
                if bytes.last() != Some(&b'\n') && reader.skip_until(b'\n').is_err() {
                    break;
                }
                Input::Invalid
            } else {
                match String::from_utf8(bytes) {
                    Ok(s)
                        if !s
                            .trim_end_matches(['\r', '\n'])
                            .chars()
                            .any(char::is_control) =>
                    {
                        Input::Line(s.trim().to_string())
                    }
                    _ => Input::Invalid,
                }
            };
            if tx.blocking_send(msg).is_err() {
                break;
            }
        }
    });
    rx
}

struct Session {
    memory: Memory,
    shelf: Shelf,
    #[cfg(feature = "live")]
    pending: Option<live::Dispatch>,
}

impl Session {
    fn offline(&self, prompt: &str) -> Result<(&'static str, String), &'static str> {
        let lower = prompt.to_lowercase();
        if lower.starts_with("remember ") {
            return Ok(("note", prompt["remember ".len()..].to_string()));
        }
        if lower == "/recall"
            || lower.contains("ask you to remember")
            || lower.contains("what did i tell you to remember")
        {
            let note = self.memory.last_note().map_err(|_| "Memory read failed.")?;
            return Ok((
                "recall",
                note.map_or("No saved note yet.".into(), |n| {
                    format!("Your saved note: {n}")
                }),
            ));
        }
        if lower == "/last" || lower.contains("what did i just ask") {
            let prior = self
                .memory
                .last_prompt()
                .map_err(|_| "Memory read failed.")?;
            return Ok((
                "recall",
                prior.map_or("This is the first turn.".into(), |p| {
                    format!("Previous message: {p}")
                }),
            ));
        }
        if let Some(reference) = prompt.strip_prefix("/source ") {
            return Ok(("source", self.shelf.resolve(reference)?.render()));
        }
        if lower.trim_end_matches(['.', '?']) == "compare those accounts" || lower == "/compare" {
            if !self.shelf.allowed {
                return Err("Document access is off. Use /allow docs for this session.");
            }
            let prior = self
                .memory
                .last_search()
                .map_err(|_| "Memory read failed.")?
                .ok_or("Search the rehearsal or badge first.")?;
            return Ok(("comparison", self.shelf.compare(&prior)?));
        }
        let query = if let Some(q) = lower.strip_prefix("/find ") {
            q
        } else if lower.starts_with('/') {
            return Err("Unknown command. Use /help.");
        } else if lower
            .split(|c: char| !c.is_alphanumeric())
            .any(|w| matches!(w, "rehearsal" | "meeting" | "badge" | "receipt"))
        {
            &lower
        } else {
            return Ok(("dialogue", "I can remember a note, recall your previous message, or look up the rehearsal. Try /help.".into()));
        };
        let hits = self.shelf.search(query)?;
        let answer = if hits.is_empty() {
            "No matching passage.".into()
        } else {
            hits.into_iter()
                .map(|h| h.render())
                .collect::<Vec<_>>()
                .join("\n")
        };
        Ok(("search", answer))
    }

    async fn turn(&mut self, prompt: &str) -> Result<(), &'static str> {
        #[cfg(feature = "live")]
        let pending = self.pending.take(); // approval always applies to the immediately preceding preview
        match prompt {
            "/help" => {
                println!("{HELP}");
                return Ok(());
            }
            "/allow docs" => {
                self.shelf.allowed = true;
                println!("Session read access: notice.md and response.txt.");
                return Ok(());
            }
            "/deny docs" => {
                self.shelf.allowed = false;
                println!("Document access off.");
                return Ok(());
            }
            "/cancel" => {
                println!("Pending request cleared.");
                return Ok(());
            }
            _ => {}
        }
        let (kind, user, backend) = if let Some(message) = prompt.strip_prefix("/live ") {
            #[cfg(feature = "live")]
            {
                let dispatch = live::Dispatch::prepare(message)?;
                println!("{}", backend::display(&dispatch.preview()));
                self.pending = Some(dispatch);
                return Ok(());
            }
            #[cfg(not(feature = "live"))]
            {
                let _ = message;
                return Err("Build with --features live to preview a provider request.");
            }
        } else if prompt == "/send" {
            #[cfg(feature = "live")]
            {
                let dispatch = pending.ok_or("No pending request.")?;
                ("live", dispatch.prompt.clone(), Backend::Live(dispatch))
            }
            #[cfg(not(feature = "live"))]
            {
                return Err("No pending request.");
            }
        } else {
            let (kind, answer) = self.offline(prompt)?;
            (kind, prompt.to_owned(), Backend::Stub(answer))
        };
        let label = if kind == "live" {
            "Provider text"
        } else {
            "Deterministic stub"
        };
        print!("{label} > ");
        let _ = io::stdout().flush();
        let result = tokio::select! {
            biased;
            signal = tokio::signal::ctrl_c() => {
                println!();
                signal.map_err(|_| "Interrupt handler failed.")?;
                return Err("Cancelled. Partial turn discarded.");
            }
            outcome = backend.stream() => outcome,
        };
        println!();
        let answer = result?;
        self.memory
            .save(kind, &user, &answer)
            .map_err(|_| "Memory write failed. Turn was not saved.")
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> std::process::ExitCode {
    let memory = match Memory::open() {
        Ok(m) => m,
        Err(_) => {
            eprintln!(
                "Cannot open demo memory. Use an empty private state directory (0700) under an existing trusted parent."
            );
            return std::process::ExitCode::FAILURE;
        }
    };
    println!(
        "QUERi | Independent Personal Intelligence\nBeyond conversation.\nOffline deterministic stub • local SQLite • document access off\n{HELP}"
    );
    let mut session = Session {
        memory,
        shelf: Shelf::default(),
        #[cfg(feature = "live")]
        pending: None,
    };
    let mut rx = input();
    loop {
        if io::stdin().is_terminal() {
            print!("you > ");
            let _ = io::stdout().flush();
        }
        let input = tokio::select! {
            signal = tokio::signal::ctrl_c() => {
                if signal.is_err() { return std::process::ExitCode::FAILURE; }
                #[cfg(feature = "live")] { session.pending = None; }
                println!("Pending request cleared. Use /quit to exit."); continue;
            }
            next = rx.recv() => next,
        };
        match input {
            None => break,
            Some(Input::Invalid) => {
                #[cfg(feature = "live")]
                {
                    session.pending = None;
                }
                println!("Rejected input. Use up to 4096 bytes including newline, plain UTF-8.");
            }
            Some(Input::Line(line)) if line == "/quit" => break,
            Some(Input::Line(line)) if !line.is_empty() => {
                if let Err(e) = session.turn(&line).await {
                    println!("QUERi | {e}");
                }
            }
            _ => {}
        }
    }
    std::process::ExitCode::SUCCESS
}
