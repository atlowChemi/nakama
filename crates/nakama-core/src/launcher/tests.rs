//! Launcher resolution from ancestry fixtures (PRD 03 AC-10). The chains follow the probes'
//! process chains (ING-P1: `claude ← disclaimer ← Claude` in Desktop, `claude ← zsh ← terminal
//! app` in a terminal); every path is a generic placeholder.

use super::*;

fn process(name: &str, path: &str) -> Ancestor {
    Ancestor {
        name: name.to_owned(),
        path: Some(path.to_owned()),
    }
}

fn unreadable(name: &str) -> Ancestor {
    Ancestor {
        name: name.to_owned(),
        path: None,
    }
}

/// A Claude Code CLI installed by its own installer.
fn cli() -> Ancestor {
    process("claude", "/Users/me/.local/share/claude/versions/2.1.0")
}

#[expect(clippy::unnecessary_wraps, reason = "compared with `resolve`'s answer")]
fn launcher(kind: LauncherKind, name: &str) -> Option<Launcher> {
    Some(Launcher::new(kind, name))
}

/// Claude Desktop's own copy of Claude Code.
const DESKTOP_AGENT: &str = "/Users/me/Library/Application Support/Claude/claude-code/2.1.0/claude.app/Contents/MacOS/claude";

#[test]
fn claude_desktop() {
    let chain = [
        process("claude", DESKTOP_AGENT),
        process(
            "disclaimer",
            "/Applications/Claude.app/Contents/Helpers/disclaimer",
        ),
        process("Claude", "/Applications/Claude.app/Contents/MacOS/Claude"),
    ];
    assert_eq!(
        resolve(&chain),
        launcher(LauncherKind::ClaudeDesktop, "Claude Desktop")
    );
}

#[test]
fn claude_desktop_after_it_quit() {
    // Desktop exited before the session's last hooks: `launchd` adopted `disclaimer`, and the
    // walk stops there. The agent's own path still says Desktop.
    let chain = [process("claude", DESKTOP_AGENT), unreadable("disclaimer")];
    assert_eq!(
        resolve(&chain),
        launcher(LauncherKind::ClaudeDesktop, "Claude Desktop")
    );
}

#[test]
fn claude_desktop_by_its_wrapper_alone() {
    // A Desktop that runs Claude Code from somewhere else is still found through its bundle.
    let chain = [
        cli(),
        process(
            "disclaimer",
            "/Applications/Claude.app/Contents/Helpers/disclaimer",
        ),
    ];
    assert_eq!(
        resolve(&chain),
        launcher(LauncherKind::ClaudeDesktop, "Claude Desktop")
    );
}

#[test]
fn terminal() {
    let chain = [
        cli(),
        process("zsh", "/bin/zsh"),
        process("login", "/usr/bin/login"),
        process(
            "Terminal",
            "/System/Applications/Utilities/Terminal.app/Contents/MacOS/Terminal",
        ),
    ];
    assert_eq!(
        resolve(&chain),
        launcher(LauncherKind::Terminal, "Terminal")
    );
}

#[test]
fn iterm() {
    let chain = [
        cli(),
        process("zsh", "/bin/zsh"),
        process("login", "/usr/bin/login"),
        process(
            "iTermServer-3.5",
            "/Applications/iTerm.app/Contents/MacOS/iTermServer",
        ),
        process("iTerm2", "/Applications/iTerm.app/Contents/MacOS/iTerm2"),
    ];
    assert_eq!(resolve(&chain), launcher(LauncherKind::Terminal, "iTerm"));
}

#[test]
fn other_terminal_apps() {
    for (bundle, shown) in [
        ("Ghostty", "Ghostty"),
        ("WezTerm", "WezTerm"),
        ("kitty", "kitty"),
    ] {
        let chain = [
            cli(),
            process("zsh", "/bin/zsh"),
            process(
                bundle,
                &format!("/Applications/{bundle}.app/Contents/MacOS/{bundle}"),
            ),
        ];
        assert_eq!(
            resolve(&chain),
            launcher(LauncherKind::Terminal, shown),
            "{bundle}"
        );
    }
}

#[test]
fn vs_code_through_its_helper_app() {
    // The integrated terminal's shell runs under a helper app nested in the IDE's bundle.
    let chain = [
        cli(),
        process("zsh", "/bin/zsh"),
        process(
            "Code Helper (Plugin)",
            "/Applications/Visual Studio Code.app/Contents/Frameworks/Code Helper (Plugin).app/Contents/MacOS/Code Helper (Plugin)",
        ),
        process(
            "Electron",
            "/Applications/Visual Studio Code.app/Contents/MacOS/Electron",
        ),
    ];
    assert_eq!(resolve(&chain), launcher(LauncherKind::Ide, "VS Code"));
}

#[test]
fn other_ides() {
    for (bundle, shown) in [
        ("Cursor", "Cursor"),
        ("Zed", "Zed"),
        ("IntelliJ IDEA CE", "IntelliJ IDEA CE"),
        ("Visual Studio Code - Insiders", "VS Code Insiders"),
    ] {
        let chain = [
            cli(),
            process(
                bundle,
                &format!("/Applications/{bundle}.app/Contents/MacOS/x"),
            ),
        ];
        assert_eq!(
            resolve(&chain),
            launcher(LauncherKind::Ide, shown),
            "{bundle}"
        );
    }
}

#[test]
fn another_launcher_app_by_its_bundle_name() {
    // An agent app that runs Claude Code itself, from its own support folder.
    let chain = [
        cli(),
        process(
            "node",
            "/Applications/Agent App.app/Contents/Resources/node",
        ),
        process(
            "Agent App",
            "/Applications/Agent App.app/Contents/MacOS/Agent App",
        ),
    ];
    assert_eq!(resolve(&chain), launcher(LauncherKind::Other, "Agent App"));
}

#[test]
fn an_app_in_the_home_folder() {
    let chain = [
        cli(),
        process(
            "Launcher",
            "/Users/me/Applications/Launcher.app/Contents/MacOS/Launcher",
        ),
    ];
    assert_eq!(resolve(&chain), launcher(LauncherKind::Other, "Launcher"));
}

#[test]
fn the_nearest_launcher_wins() {
    // tmux started from iTerm: the session runs in tmux, wherever tmux was started.
    let chain = [
        cli(),
        process("zsh", "/bin/zsh"),
        process("tmux", "/opt/homebrew/bin/tmux"),
        process("iTerm2", "/Applications/iTerm.app/Contents/MacOS/iTerm2"),
    ];
    assert_eq!(resolve(&chain), launcher(LauncherKind::Terminal, "tmux"));
}

#[test]
fn multiplexers_and_remote_shells() {
    for (name, shown) in [
        ("tmux", "tmux"),
        ("screen", "screen"),
        ("sshd-session", "SSH"),
        ("mosh-server", "Mosh"),
    ] {
        // Adopted by launchd: the walk ends at the multiplexer.
        let chain = [cli(), process("zsh", "/bin/zsh"), unreadable(name)];
        assert_eq!(
            resolve(&chain),
            launcher(LauncherKind::Terminal, shown),
            "{name}"
        );
    }
}

#[test]
fn unknown_when_nothing_is_known() {
    assert_eq!(resolve(&[]), None);
    assert_eq!(resolve(&[cli()]), None);
    // A script started by launchd (cron, a LaunchAgent).
    let chain = [
        cli(),
        process("bash", "/bin/bash"),
        process("python3", "/usr/bin/python3"),
    ];
    assert_eq!(resolve(&chain), None);
}

#[test]
fn the_agent_itself_is_not_its_launcher() {
    // An agent running from some app bundle of its own does not name itself.
    let chain = [process(
        "agent",
        "/Applications/Agent.app/Contents/MacOS/agent",
    )];
    assert_eq!(resolve(&chain), None);
}

#[test]
fn a_bare_app_suffix_is_not_a_bundle() {
    let chain = [cli(), process("x", "/opt/.app/bin/x")];
    assert_eq!(resolve(&chain), None);
}

#[test]
fn a_claude_started_from_a_desktop_session_is_desktop() {
    // `claude -p` from a Desktop session's shell: the CLI, the shell, then Desktop's agent.
    let wrapped = [
        cli(),
        process("zsh", "/bin/zsh"),
        process("claude", DESKTOP_AGENT),
        process(
            "disclaimer",
            "/Applications/Claude.app/Contents/Helpers/disclaimer",
        ),
    ];
    let adopted = [
        cli(),
        process("zsh", "/bin/zsh"),
        process("claude", DESKTOP_AGENT),
    ];
    for chain in [&wrapped[..], &adopted[..]] {
        assert_eq!(
            resolve(chain),
            launcher(LauncherKind::ClaudeDesktop, "Claude Desktop")
        );
    }
}

#[test]
fn a_restored_iterm_session_under_its_server() {
    // After a restart iTerm restores sessions under its server, from its support folder, which
    // launchd adopts.
    let chain = [
        cli(),
        process("zsh", "/bin/zsh"),
        process("login", "/usr/bin/login"),
        process(
            "iTermServer-3.5",
            "/Users/me/Library/Application Support/iTerm2/iTermServer-3.5.10",
        ),
    ];
    assert_eq!(resolve(&chain), launcher(LauncherKind::Terminal, "iTerm"));
}

#[test]
fn a_multiplexer_by_its_executable_when_it_renamed_itself() {
    let chain = [
        cli(),
        process("zsh", "/bin/zsh"),
        process("tmux: server", "/opt/homebrew/bin/tmux"),
    ];
    assert_eq!(resolve(&chain), launcher(LauncherKind::Terminal, "tmux"));
}

/// A process table fixture: for each PID, its entry, its path and, for the user's own processes,
/// its start time.
#[derive(Debug, Default)]
struct Table(HashMap<u32, (Entry, Option<&'static str>, Option<u64>)>);

impl Table {
    fn with(
        mut self,
        pid: u32,
        parent: u32,
        name: &str,
        path: &'static str,
        started: Option<u64>,
    ) -> Self {
        let entry = Entry {
            name: name.to_owned(),
            parent,
        };
        self.0.insert(pid, (entry, Some(path), started));
        self
    }

    /// A terminal session: Terminal (as the user) → `login` (as root) → zsh → claude (PID 13).
    fn terminal() -> Self {
        Self::default()
            .with(
                10,
                1,
                "Terminal",
                "/System/Applications/Utilities/Terminal.app/Contents/MacOS/Terminal",
                Some(1),
            )
            .with(11, 10, "login", "/usr/bin/login", None)
            .with(12, 11, "zsh", "/bin/zsh", Some(2))
            .with(
                13,
                12,
                "claude",
                "/Users/me/.local/share/claude/versions/2.1.0",
                Some(5),
            )
    }
}

impl ProcessTable for Table {
    fn started(&self, pid: u32) -> Option<Timestamp> {
        self.0.get(&pid)?.2.map(Timestamp::from_micros)
    }

    fn entry(&self, pid: u32) -> Option<Entry> {
        Some(self.0.get(&pid)?.0.clone())
    }

    fn path(&self, pid: u32) -> Option<String> {
        self.0.get(&pid)?.1.map(str::to_owned)
    }
}

#[test]
fn the_walk_passes_processes_of_another_user() {
    // `login` runs as root: its start time is not readable, its name, parent and path are.
    let table = Table::terminal();
    assert_eq!(
        of_process_in(&table, 13, Timestamp::from_micros(10)),
        launcher(LauncherKind::Terminal, "Terminal")
    );
}

#[test]
fn the_walk_stops_at_a_process_it_cannot_read() {
    let mut table = Table::terminal();
    table.0.remove(&11);
    assert_eq!(of_process_in(&table, 13, Timestamp::from_micros(10)), None);
    assert_eq!(ancestry(&table, 13).map(|chain| chain.len()), Some(2));
}

#[test]
fn a_process_started_after_the_event_is_not_trusted() {
    let table = Table::terminal();
    let terminal = launcher(LauncherKind::Terminal, "Terminal");
    // The agent started at 5: an event at 5 or later may be its own.
    assert_eq!(
        of_process_in(&table, 13, Timestamp::from_micros(5)),
        terminal
    );
    assert_eq!(of_process_in(&table, 13, Timestamp::from_micros(4)), None);
    assert!(!reused(
        Timestamp::from_micros(5),
        Timestamp::from_micros(5)
    ));
    assert!(reused(Timestamp::from_micros(6), Timestamp::from_micros(5)));
}

#[test]
fn the_cache_walks_each_process_once() {
    #[derive(Debug)]
    struct Counting(Table, std::cell::Cell<usize>);
    impl ProcessTable for Counting {
        fn started(&self, pid: u32) -> Option<Timestamp> {
            self.0.started(pid)
        }
        fn entry(&self, pid: u32) -> Option<Entry> {
            self.1.set(self.1.get() + 1);
            self.0.entry(pid)
        }
        fn path(&self, pid: u32) -> Option<String> {
            self.0.path(pid)
        }
    }
    let table = Counting(Table::terminal(), std::cell::Cell::new(0));
    let mut cache = LauncherCache::default();
    let terminal = launcher(LauncherKind::Terminal, "Terminal");
    assert_eq!(
        cache.of_process_in(&table, 13, Timestamp::from_micros(10)),
        terminal
    );
    let walked = table.1.get();
    assert_eq!(
        cache.of_process_in(&table, 13, Timestamp::from_micros(11)),
        terminal
    );
    assert_eq!(table.1.get(), walked, "asked again: no walk");

    // The PID now belongs to another process (another start time): walked again.
    let mut reused = Counting(
        Table::terminal().with(13, 12, "claude", "/opt/x/.app-less/claude", Some(7)),
        std::cell::Cell::new(0),
    );
    reused.0.0.get_mut(&12).unwrap().1 = Some("/bin/zsh");
    assert_eq!(
        cache.of_process_in(&reused, 13, Timestamp::from_micros(20)),
        terminal
    );
    assert!(reused.1.get() > 0);
    // An event from before the process started is not its own, cached or not.
    assert_eq!(
        cache.of_process_in(&reused, 13, Timestamp::from_micros(6)),
        None
    );
}

#[test]
fn launchd_and_no_process_are_unknown() {
    let table = Table::terminal().with(1, 0, "launchd", "/sbin/launchd", Some(0));
    assert_eq!(of_process_in(&table, 1, Timestamp::from_micros(10)), None);
    assert_eq!(of_process_in(&table, 0, Timestamp::from_micros(10)), None);
    // The agent's own start time is needed: without it, nothing is trusted.
    let mut unreadable = Table::terminal();
    unreadable.0.get_mut(&13).unwrap().2 = None;
    assert_eq!(
        of_process_in(&unreadable, 13, Timestamp::from_micros(10)),
        None
    );
}

#[cfg(target_os = "macos")]
#[test]
fn reads_this_process_ancestry() {
    let pid = std::process::id();
    assert!(LiveTable.started(pid).unwrap() <= Timestamp::now());
    let chain = ancestry(&LiveTable, pid).expect("this process");
    assert!(chain.len() >= 2, "{chain:?}");
    let own = chain[0].path.as_deref().expect("this test's path");
    let exe = std::env::current_exe().expect("the test binary");
    assert_eq!(Path::new(own).file_name(), exe.file_name());
}

#[cfg(target_os = "macos")]
#[test]
fn reads_a_process_of_another_user() {
    // launchd runs as root: the short info and the path are readable, as for `login`.
    let entry = LiveTable.entry(1).expect("launchd's entry");
    assert_eq!(entry.name, "launchd");
    assert_eq!(entry.parent, 0);
    assert_eq!(LiveTable.path(1).as_deref(), Some("/sbin/launchd"));
}

#[cfg(target_os = "macos")]
#[test]
fn a_reused_pid_is_not_trusted() {
    // This process started after the event: the PID was someone else's then.
    assert_eq!(
        of_process(std::process::id(), Timestamp::from_micros(1_000_000)),
        None
    );
}

#[test]
fn a_missing_process_has_no_launcher() {
    assert_eq!(of_process(u32::MAX, Timestamp::now()), None);
}
