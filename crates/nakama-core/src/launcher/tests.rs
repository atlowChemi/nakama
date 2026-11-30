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

#[cfg(target_os = "macos")]
#[test]
fn reads_this_process_ancestry() {
    let (started, chain) = ancestry(std::process::id()).expect("this process");
    assert!(started <= Timestamp::now());
    assert!(chain.len() >= 2, "{chain:?}");
    let own = chain[0].path.as_deref().expect("this test's path");
    let exe = std::env::current_exe().expect("the test binary");
    assert_eq!(Path::new(own).file_name(), exe.file_name());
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
