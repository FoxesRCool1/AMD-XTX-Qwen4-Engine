//! Crossterm adapter. The UI never owns a worker or performs inference.
use super::*;
use chat::Chat;
use crossterm::{
    cursor,
    event::{self, Event, EventStream, KeyCode as K, KeyEvent, KeyEventKind, KeyModifiers as M},
    execute, terminal,
};
use futures_util::StreamExt;
use std::{
    collections::VecDeque,
    io::{self, IsTerminal, Write},
};
use unicode_segmentation::UnicodeSegmentation;
use unicode_width::UnicodeWidthStr;

mod admission;
mod dashboard;
mod git;
mod input;
mod menu;
mod panels;
mod pending;
mod preferences;
mod project;
mod render;
mod settings;
mod style;
mod transcript;
mod viewport;
use admission::{Placement, private_command};
use transcript::{Log, Role};

#[derive(Default)]
pub struct Flags {
    pub tui: bool,
    pub plain: bool,
    pub ascii: bool,
    pub events: bool,
    pub empty_project: bool,
}
impl Flags {
    pub fn enabled(&self, json: bool) -> bool {
        self.tui && !self.plain && !json && io::stdin().is_terminal() && io::stdout().is_terminal()
    }
}
pub fn clean(s: &str) -> String {
    s.chars()
        .filter(|&c| {
            matches!(c, '\n' | '\t')
                || (!c.is_control() && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        })
        .collect()
}
struct Terminal;
impl Terminal {
    fn enter() -> Result<Self> {
        terminal::enable_raw_mode()?;
        let guard = Self;
        execute!(
            io::stdout(),
            terminal::EnterAlternateScreen,
            event::EnableBracketedPaste,
            cursor::Hide
        )?;
        Ok(guard)
    }
}
impl Drop for Terminal {
    fn drop(&mut self) {
        let _ = execute!(
            io::stdout(),
            cursor::Show,
            event::DisableBracketedPaste,
            terminal::LeaveAlternateScreen
        );
        let _ = terminal::disable_raw_mode();
    }
}

/// First pause before an HTTP server that did not answer is asked again.
const RETRY: Duration = Duration::from_secs(2);

#[derive(Default)]
struct Ui {
    /// A key was pressed since the last look.
    used: bool,
    w: usize,
    h: usize,
    mono: bool,
    prefs: preferences::Preferences,
    answer: String,
    ascii: bool,
    draft: String,
    pos: usize,
    undo: VecDeque<(String, usize)>,
    history: VecDeque<String>,
    browsing: Option<(usize, String, usize)>,
    pending_review: Option<Value>,
    panel: String,
    items: Vec<(String, String)>,
    selected: usize,
    filter: String,
    queue: VecDeque<pending::Queued>,
    #[cfg(test)]
    queue_limit: Option<usize>,
    running: bool,
    stop: bool,
    quit: bool,
    log: Log,
    notice: String,
    pending: pending::Pending,
    truecolor: bool,
    autosave: bool,
    main_stream: bool,
    side_stream: bool,
    live_input: Option<tokio::sync::mpsc::Sender<io::Result<String>>>,
    metrics: Value,
    context: Value,
    rev: i64,
    seq: u64,
    session: String,
    identity: String,
    drafts: std::collections::HashMap<String, String>,
    branch: String,
    path: String,
    git: String,
    config: Value,
    values: Option<control::Values>,
    tools: Vec<String>,
    last_mcp_error: Option<String>,
    number: String,
    engine_tab: Option<usize>,
    dashboard: Option<dashboard::View>,
    can_undo_settings: bool,
    role_budget: bool,
    trust: bool,
    readback: Value,
    decode_history: VecDeque<f64>,
    recent: VecDeque<String>,
    checks: bool,
    edits: bool,
    native: bool,
    dirty: bool,
    files: Vec<String>,
    generated: u64,
    roles: Value,
    private: PathBuf,
    started: Option<Instant>,
}
mod state;
#[cfg(test)]
mod tests;
struct Screen {
    ui: Ui,
    keys: EventStream,
    resize: tokio::signal::unix::Signal,
    frame: Instant,
    git: git::Watch,
    /// The process has to end, because of a signal or because the terminal is gone. What still runs then has
    /// until this moment to end and to save.
    over: Option<tokio::time::Instant>,
    lost: Option<anyhow::Error>,
}
impl Screen {
    async fn tick(&mut self) {
        if let Err(e) = self.step().await {
            self.lost = Some(e);
            self.close();
        }
    }
    /// The running turn still gets its regular end.
    fn close(&mut self) {
        self.over = Some(tokio::time::Instant::now() + Duration::from_secs(3));
        self.ui.stop = self.ui.running;
    }
    async fn step(&mut self) -> Result<()> {
        let ui = &mut self.ui;
        tokio::select! {
            _=signals::end()=>self.close(),
            e=self.keys.next()=>match e.context("terminal ended")??{
                Event::Resize(w,h)=>{ui.w=w as usize;ui.h=h as usize;ui.dirty=true;}
                Event::Paste(text)=>{if ui.panel.is_empty(){ui.insert(&clean(&text.replace("\r\n","\n").replace('\r',"\n")));}},
                Event::Key(k) if k.kind!=KeyEventKind::Release=>{self.git.used.notify_one();ui.used=true;ui.key(k)?}
                _=>{}
            },
            Some(())=self.resize.recv()=>{let (w,h)=terminal::size()?;ui.w=w.into();ui.h=h.into();ui.dirty=true;}
            Ok(())=self.git.line.changed()=>{ui.git=self.git.line.borrow_and_update().clone();ui.dirty=true;}
            _=tokio::time::sleep_until(self.frame.into()),if ui.dirty=>{
                ui.update_dashboard();
                let frame=ui.render();
                let mut out=io::stdout().lock();
                out.write_all(frame.as_bytes())?;out.flush()?;
                ui.dirty=false;self.frame=Instant::now()+Duration::from_millis(17);
            }
            _=tokio::signal::ctrl_c()=>{ui.key(KeyEvent::new(K::Char('c'),M::CONTROL))?;}
        }
        Ok(())
    }
    async fn drive(&mut self, chat: &mut Chat, line: &str) -> Result<Value> {
        let cancel = chat.db.cancel.clone();
        let (feed, mut rx) = events::Feed::new(self.ui.rev);
        let (sender, mut input) = tokio::sync::mpsc::channel(32);
        let live = live::accepts(line);
        self.ui.live_input = live.then_some(sender);
        let op = events::FEED.scope(feed, async {
            if live {
                live::RECEIPT
                    .scope(Default::default(), live::execute(chat, line, &mut input))
                    .await
            } else {
                chat.execute("chat", line, None, false).await
            }
        });
        tokio::pin!(op);
        loop {
            tokio::select! {
                Some(e)=rx.recv()=>self.ui.receive(e),
                result=&mut op=>{
                    while let Ok(e)=rx.try_recv(){self.ui.receive(e);}
                    return result
                },
                _=tokio::time::sleep_until(self.over.unwrap_or_else(tokio::time::Instant::now)),if self.over.is_some()=>bail!("cancelled"),
                _=self.tick(),if self.over.is_none()=>{
                    if self.ui.stop {
                        if let Some(tx)=&self.ui.live_input {
                            let _=tx.try_send(Ok("/stop".into()));
                            self.ui.clear_queue();
                        }
                        fs::write(&cancel,"cancel")?;
                        self.ui.stop=false;
                        self.ui.notice="Stopping".into();
                        if line.starts_with("/btw ")||line.starts_with("/engine " )||line.starts_with("/compact")||line.starts_with("/attach ")||(line.starts_with("/mcp ")&&!line.starts_with("/mcp call ")){bail!("cancelled")}
                    }
                }
            }
        }
    }
}
pub async fn run(chat: Chat, flags: Flags, session: &str, notes: &[String]) -> Result<()> {
    // Listens all the time, so that no signal falls between two looks of the loop.
    let listen = async {
        signals::end().await;
        std::future::pending::<()>().await
    };
    let result = tokio::select! {
        _ = listen => unreachable!(),
        result = session_loop(chat, flags, session, notes) => result,
    };
    signals::settle_terminate();
    result
}

/// Says what was not started, where the user can still read it after the terminal client has ended.
fn unstarted(ui: &Ui) {
    let hidden = |line: &str| clean(admission::public(line));
    for line in &ui.queue {
        eprintln!("agent: not started: {}", hidden(&line.text));
    }
    if !ui.draft.is_empty() {
        eprintln!("agent: not sent: {}", hidden(&ui.draft));
    }
}

async fn session_loop(mut chat: Chat, flags: Flags, session: &str, notes: &[String]) -> Result<()> {
    let mut project = project::Project::open(&chat, flags.empty_project);
    let prefs = preferences::Preferences::read()?;
    let guard = Terminal::enter()?;
    let (w, h) = terminal::size()?;
    let mut ui = Ui {
        w: w.into(),
        h: h.into(),
        mono: std::env::var_os("NO_COLOR").is_some(),
        truecolor: matches!(
            std::env::var("COLORTERM").as_deref(),
            Ok("truecolor" | "24bit")
        ),
        ascii: flags.ascii || prefs.ascii,
        prefs,
        session: session.to_string(),
        path: chat.root.display().to_string(),
        notice: "Ready · Ctrl+P actions".into(),
        ..Default::default()
    };
    ui.reload(&chat);
    ui.sync(&chat);
    let shown = ui.prefs.show("git");
    let git = git::watch(chat.root.clone(), chat.opts.policy.trust, shown);
    let mut screen = Screen {
        ui,
        keys: EventStream::new(),
        resize: tokio::signal::unix::signal(tokio::signal::unix::SignalKind::window_change())?,
        frame: Instant::now(),
        git,
        over: None,
        lost: None,
    };
    let ui = &mut screen.ui;
    ui.log.add(
        Role::Plain,
        "Crimson    F5 Engine    Ctrl+P actions    /help",
    );
    // The error output disappears behind the terminal client.
    notes.iter().for_each(|note| ui.log.add(Role::Status, note));
    ui.enqueue("/engine refresh", Placement::Back);
    // A server that does not answer is asked after 2, 4, 8 and then every 15 seconds, and soon after a key.
    let (mut asked, mut wait) = (tokio::time::Instant::now(), RETRY);
    while !screen.ui.quit && screen.over.is_none() {
        // The turn can see the signal before the terminal does. Nothing new starts then.
        if signals::ended() {
            screen.close();
            break;
        }
        if screen.ui.pending_review.is_some() && screen.ui.panel.is_empty() {
            screen.ui.show_review();
        }
        if screen.ui.panel.starts_with("Queue")
            || screen.ui.pending_review.is_some()
            || screen.ui.panel == "Review change"
        {
            screen.tick().await;
            continue;
        }
        let Some(pending::Queued { text: line, .. }) = screen.ui.queue.pop_front() else {
            if std::mem::take(&mut screen.ui.used) {
                wait = RETRY;
            }
            tokio::select! {
                _ = screen.tick() => {}
                _ = tokio::time::sleep_until(asked + wait), if chat.engine.config.is_null() && chat.backend.is_http() => {
                    let refresh = chat.engine.refresh(&chat.backend);
                    tokio::pin!(refresh);
                    // Stay responsive while waiting for a late-starting server.
                    while screen.ui.queue.is_empty() && !screen.ui.quit && screen.over.is_none() {
                        tokio::select! {
                            _ = &mut refresh => break,
                            _ = screen.tick() => {}
                        }
                    }
                    asked = tokio::time::Instant::now();
                    wait = (wait * 2).min(Duration::from_secs(15));
                }
            }
            if screen.ui.config.is_null() && !chat.engine.config.is_null() {
                project.permissions(&mut chat, &mut screen.ui);
                screen.ui.sync(&chat);
            }
            continue;
        };
        if line == "/quit" && !screen.ui.draft.is_empty() {
            screen.ui.notice = "Draft kept. Ctrl+U then Ctrl+D to exit".into();
            continue;
        }
        if line == "/quit" {
            break;
        }
        let ui = &mut screen.ui;
        ui.running = true;
        ui.seq = 0;
        ui.started = Some(Instant::now());
        ui.dirty = true;
        ui.notice = "Working · Esc stop".into();
        let initial = line == "/engine refresh";
        if line.starts_with("/swarm ")
            || line.starts_with("/swarm2 ")
            || (chat.opts.settings.swarm && !chat::command_line(&line))
        {
            ui.roles = Value::Null;
        }
        if !initial {
            ui.begin(&line);
        }
        let before = chat.s.tree.clone();
        let mut result = screen.drive(&mut chat, &line).await;
        screen.ui.live_input = None;
        if result.is_err() {
            chat.recover()?;
        }
        let ui = &mut screen.ui;
        project.complete(&mut chat, &line, &before, &mut result, ui);
        ui.refresh_history(&chat, &line);
        if initial && result.is_ok() {
            ui.running = false;
            ui.notice = "Ready · Ctrl+P actions".into();
        } else {
            ui.finish(&line, result);
        }
    }
    drop(guard);
    if screen.over.is_some() {
        unstarted(&screen.ui);
    }
    screen.lost.map_or(Ok(()), Err)
}
