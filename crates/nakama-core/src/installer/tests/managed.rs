//! Managed settings (PRD 05 FR-7, AC-6): every way Claude Code's policy, or the user's own
//! settings, keeps Nakama's hooks from running blocks Connect, writes nothing, and is flagged on a
//! connected integration. The managed files are only read.
//!
//! The fixtures are in `tests/fixtures/managed/`; each test copies them into its own temporary
//! home, where `Paths::for_home` puts the system locations.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

use super::super::{Action, HookBlock, InstallError, Integration, TargetState};
use super::{Home, run};

fn managed_fixture(name: &str) -> Vec<u8> {
    let path: PathBuf = [
        env!("CARGO_MANIFEST_DIR"),
        "src/installer/tests/fixtures/managed",
        name,
    ]
    .iter()
    .collect();
    fs::read(&path).unwrap_or_else(|e| panic!("{}: {e}", path.display()))
}

/// Where a source lives in the test home.
enum Source {
    /// `managed-settings.json`.
    File,
    /// `managed-settings.d/<name>`.
    DropIn(&'static str),
    /// The managed preferences plist.
    Preferences,
    /// The cached server-managed settings.
    Remote,
    /// The user's `~/.claude/settings.json`.
    User,
}

impl Home {
    fn source_path(&self, source: &Source) -> PathBuf {
        match source {
            Source::File => self.paths.managed_dir.join("managed-settings.json"),
            Source::DropIn(name) => self.paths.managed_dir.join("managed-settings.d").join(name),
            Source::Preferences => self.paths.managed_preferences[0].clone(),
            Source::Remote => self.paths.claude_config_dir.join("remote-settings.json"),
            Source::User => self.settings(),
        }
    }

    fn put(&self, source: &Source, bytes: &[u8]) -> PathBuf {
        let path = self.source_path(source);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, bytes).unwrap();
        path
    }

    fn put_fixture(&self, source: &Source, fixture: &str) -> PathBuf {
        self.put(source, &managed_fixture(fixture))
    }

    /// Every file in the home with its bytes and modification time.
    fn snapshot(&self) -> BTreeMap<PathBuf, (Vec<u8>, std::time::SystemTime)> {
        fn walk(dir: &Path, out: &mut BTreeMap<PathBuf, (Vec<u8>, std::time::SystemTime)>) {
            for entry in fs::read_dir(dir).into_iter().flatten().flatten() {
                let path = entry.path();
                if path.is_dir() {
                    walk(&path, out);
                } else {
                    let modified = entry.metadata().unwrap().modified().unwrap();
                    out.insert(path.clone(), (fs::read(&path).unwrap(), modified));
                }
            }
        }
        let mut out = BTreeMap::new();
        walk(self.dir.path(), &mut out);
        out
    }
}

/// Connect is refused with these blocks, and nothing at all is written.
fn assert_connect_blocked(home: &Home, expected: &[HookBlock]) {
    let integration = home.claude_code();
    let before = home.snapshot();
    match integration.plan(Action::Connect) {
        Err(InstallError::HooksBlocked { path, blocks }) => {
            assert_eq!(blocks, expected);
            assert_eq!(path, expected[0].source());
        }
        other => panic!("expected HooksBlocked, got {other:?}"),
    }
    assert_eq!(integration.hook_policy().blocks, expected);
    assert_eq!(home.snapshot(), before, "nothing written, nothing touched");
}

fn assert_connect_allowed(home: &Home) {
    let integration = home.claude_code();
    assert!(integration.hook_policy().allows_hooks());
    assert!(integration.plan(Action::Connect).is_ok());
}

/// AC-6: `allowManagedHooksOnly` in `managed-settings.json`.
#[test]
fn managed_hooks_only_blocks_connect() {
    let home = Home::new();
    let source = home.put_fixture(&Source::File, "managed-hooks-only.json");
    assert_connect_blocked(&home, &[HookBlock::ManagedHooksOnly { source }]);
}

#[test]
fn a_managed_disable_all_hooks_blocks_connect() {
    let home = Home::new();
    let source = home.put_fixture(&Source::File, "disable-all-hooks.json");
    assert_connect_blocked(&home, &[HookBlock::DisabledByPolicy { source }]);
}

#[test]
fn the_users_disable_all_hooks_blocks_connect() {
    let home = Home::new();
    let source = home.put_fixture(&Source::User, "disable-all-hooks.json");
    assert_connect_blocked(&home, &[HookBlock::DisabledByUser { source }]);
}

/// Both keys at once are both reported, the lock first.
#[test]
fn every_block_is_reported() {
    let home = Home::new();
    let file = home.put(
        &Source::File,
        br#"{"allowManagedHooksOnly": true, "disableAllHooks": true}"#,
    );
    assert_connect_blocked(
        &home,
        &[
            HookBlock::ManagedHooksOnly {
                source: file.clone(),
            },
            HookBlock::DisabledByPolicy { source: file },
        ],
    );
}

/// The MDM plist, XML or binary, as Claude Code reads the `com.anthropic.claudecode` domain.
#[test]
fn the_managed_preferences_plist_blocks_connect() {
    let home = Home::new();
    let source = home.put_fixture(&Source::Preferences, "managed-hooks-only.plist");
    assert_connect_blocked(
        &home,
        &[HookBlock::ManagedHooksOnly {
            source: source.clone(),
        }],
    );

    let xml =
        plist::Value::from_reader_xml(&managed_fixture("managed-hooks-only.plist")[..]).unwrap();
    let mut binary = Vec::new();
    xml.to_writer_binary(&mut binary).unwrap();
    home.put(&Source::Preferences, &binary);
    assert_connect_blocked(&home, &[HookBlock::ManagedHooksOnly { source }]);
}

/// The cached server-managed settings apply at startup, so they count.
#[test]
fn cached_server_managed_settings_block_connect() {
    let home = Home::new();
    let source = home.put_fixture(&Source::Remote, "managed-hooks-only.json");
    assert_connect_blocked(&home, &[HookBlock::ManagedHooksOnly { source }]);
}

/// Drop-ins merge after `managed-settings.json`, in alphabetical order; hidden and non-`.json`
/// files are ignored.
#[test]
fn drop_ins_merge_in_order() {
    let home = Home::new();
    home.put_fixture(&Source::File, "unrelated-policy.json");
    home.put_fixture(&Source::DropIn(".hidden.json"), "managed-hooks-only.json");
    home.put_fixture(
        &Source::DropIn("hooks.json.disabled"),
        "managed-hooks-only.json",
    );
    assert_connect_allowed(&home);

    home.put_fixture(&Source::DropIn("20-off.json"), "disable-all-hooks.json");
    let on = home.put_fixture(&Source::DropIn("10-on.json"), "allows-hooks.json");
    let last = home.source_path(&Source::DropIn("20-off.json"));
    assert_connect_blocked(&home, &[HookBlock::DisabledByPolicy { source: last }]);

    fs::rename(&on, home.source_path(&Source::DropIn("30-on.json"))).unwrap();
    assert_connect_allowed(&home);
}

/// Claude Code drops a `disableAllHooks` that is not a JSON Boolean, even `"true"`.
#[test]
fn a_quoted_boolean_is_ignored() {
    let home = Home::new();
    home.put_fixture(&Source::File, "disable-all-hooks-quoted.json");
    home.put_fixture(&Source::User, "disable-all-hooks-quoted.json");
    assert_connect_allowed(&home);
}

/// A managed `disableAllHooks: false` outranks the user's `true`.
#[test]
fn a_managed_value_outranks_the_users() {
    let home = Home::new();
    home.put_fixture(&Source::User, "disable-all-hooks.json");
    home.put_fixture(&Source::File, "allows-hooks.json");
    assert_connect_allowed(&home);
}

/// By default the highest source with any key is the whole policy: a lower source's lock is
/// ignored. When that source asks to merge, the strictest lock of any source applies.
#[test]
fn the_highest_source_wins_unless_it_merges() {
    let home = Home::new();
    let file = home.put_fixture(&Source::File, "managed-hooks-only.json");
    home.put_fixture(&Source::Remote, "unrelated-policy.json");
    assert_connect_allowed(&home);

    home.put_fixture(&Source::Remote, "merge-sources.json");
    assert_connect_blocked(&home, &[HookBlock::ManagedHooksOnly { source: file }]);
}

/// A policy that does not touch hooks, a managed file that is not JSON, or one that cannot be
/// read blocks nothing; the last two are noted.
#[test]
fn other_policies_and_unreadable_files_block_nothing() {
    let home = Home::new();
    home.put_fixture(&Source::File, "unrelated-policy.json");
    let broken = home.put(
        &Source::DropIn("broken.json"),
        b"{\"allowManagedHooksOnly\": tr",
    );
    assert_connect_allowed(&home);
    let policy = home.claude_code().hook_policy();
    assert_eq!(
        policy.unreadable.iter().map(|(p, _)| p).collect::<Vec<_>>(),
        [&broken]
    );
}

/// A policy that arrives after Connect is flagged by verify. Disconnect still works, and so does
/// repair, so the entries are right once the policy lifts.
#[test]
fn a_policy_after_connect_is_flagged() {
    let home = Home::new();
    let integration = home.claude_code();
    run(&integration, Action::Connect);
    assert!(integration.verify().hooks_blocked.is_empty());

    let source = home.put_fixture(&Source::File, "managed-hooks-only.json");
    let health = integration.verify();
    assert_eq!(
        health.hooks_blocked,
        [HookBlock::ManagedHooksOnly { source }]
    );
    assert!(
        health
            .targets
            .iter()
            .all(|t| t.state == TargetState::Connected)
    );

    fs::remove_file(home.paths.guard()).unwrap();
    assert!(integration.repair_on_launch().error.is_none());
    assert!(home.paths.guard().exists());

    run(&integration, Action::Disconnect);
    assert!(!home.settings().exists());
}

/// The managed files are only read: Connect, verify, repair and Disconnect leave their bytes and
/// modification times as they were, and put no backup or temporary file next to them.
#[test]
fn managed_files_are_never_written() {
    let home = Home::new();
    home.put_fixture(&Source::File, "unrelated-policy.json");
    home.put_fixture(&Source::DropIn("10-merge.json"), "merge-sources.json");
    home.put_fixture(&Source::Preferences, "managed-hooks-only.plist");
    home.put_fixture(&Source::Remote, "allows-hooks.json");
    let managed = |snapshot: &BTreeMap<PathBuf, _>| -> Vec<PathBuf> {
        snapshot
            .keys()
            .filter(|p| {
                p.starts_with(&home.paths.managed_dir)
                    || home
                        .paths
                        .managed_preferences
                        .iter()
                        .any(|m| p.starts_with(m.parent().unwrap()))
                    || p.ends_with("remote-settings.json")
            })
            .cloned()
            .collect()
    };
    let before = home.snapshot();

    let integration: Integration = home.claude_code();
    let _ = integration.plan(Action::Connect);
    let _ = integration.verify();
    let _ = integration.repair_on_launch();
    let _ = integration.plan(Action::Disconnect);

    let after = home.snapshot();
    assert_eq!(managed(&after), managed(&before));
    for path in managed(&before) {
        assert_eq!(after[&path], before[&path], "{}", path.display());
    }
}

/// `allowManagedHooksOnly` fails closed: a Boolean as written, `"true"`/`"false"` as Booleans
/// (MDM plists write strings), `null` as unset, and anything else as restrictive.
#[test]
fn managed_hooks_only_fails_closed() {
    for (value, blocks) in [
        ("true", true),
        ("false", false),
        ("\"true\"", true),
        ("\"false\"", false),
        ("1", true),
        ("0", true),
        ("\"yes\"", true),
        ("{\"x\": 1}", true),
        ("null", false),
    ] {
        let home = Home::new();
        let source = home.put(
            &Source::File,
            format!(r#"{{"allowManagedHooksOnly": {value}, "model": "x"}}"#).as_bytes(),
        );
        let policy = home.claude_code().hook_policy();
        let expected: &[HookBlock] = if blocks {
            &[HookBlock::ManagedHooksOnly { source }]
        } else {
            &[]
        };
        assert_eq!(policy.blocks, expected, "allowManagedHooksOnly: {value}");
    }
}

/// `strictPluginOnlyCustomization` blocks user hooks when it is `true`, names `"hooks"`, or is
/// neither a Boolean nor an array (treated as `true`). An array without `"hooks"` locks other
/// surfaces only.
#[test]
fn plugin_only_customization_blocks_user_hooks() {
    for (value, blocks) in [
        ("true", true),
        ("false", false),
        ("[\"skills\", \"hooks\"]", true),
        ("[\"skills\", \"mcp\"]", false),
        ("[]", false),
        ("\"hooks\"", true),
        ("3", true),
        ("null", false),
    ] {
        let home = Home::new();
        let source = home.put(
            &Source::Preferences,
            plist_with("strictPluginOnlyCustomization", value).as_bytes(),
        );
        let policy = home.claude_code().hook_policy();
        let expected: &[HookBlock] = if blocks {
            &[HookBlock::PluginOnly { source }]
        } else {
            &[]
        };
        assert_eq!(
            policy.blocks, expected,
            "strictPluginOnlyCustomization: {value}"
        );
    }
}

/// An XML plist dictionary with `key` set to the JSON `value`, plus an unrelated key.
fn plist_with(key: &str, value: &str) -> String {
    fn xml(value: &serde_json::Value) -> String {
        match value {
            serde_json::Value::Bool(true) => "<true/>".to_owned(),
            serde_json::Value::Bool(false) => "<false/>".to_owned(),
            serde_json::Value::Number(n) => format!("<integer>{n}</integer>"),
            serde_json::Value::String(s) => format!("<string>{s}</string>"),
            serde_json::Value::Array(items) => {
                format!(
                    "<array>{}</array>",
                    items.iter().map(xml).collect::<String>()
                )
            }
            _ => String::new(),
        }
    }
    let value: serde_json::Value = serde_json::from_str(value).unwrap();
    let entry = if value.is_null() {
        String::new()
    } else {
        format!("<key>{key}</key>{}", xml(&value))
    };
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<plist version=\"1.0\"><dict>{entry}\
         <key>model</key><string>x</string></dict></plist>\n"
    )
}

/// A source holding only control keys, or only `null`s, does not count: the next source's
/// policy applies. It still says how sources combine when it carries `managedSourcesBehavior`
/// and is the highest that does.
#[test]
fn a_source_with_only_control_keys_or_nulls_does_not_count() {
    for remote in [
        r#"{"managedSourcesBehavior": "first-wins", "wslInheritsWindowsSettings": true}"#,
        r#"{"model": null, "allowManagedHooksOnly": null}"#,
    ] {
        let home = Home::new();
        home.put(&Source::Remote, remote.as_bytes());
        let source = home.put_fixture(&Source::File, "managed-hooks-only.json");
        assert_connect_blocked(&home, &[HookBlock::ManagedHooksOnly { source }]);
    }

    // The behavior alone, at the top: the MDM policy and the file then merge.
    let home = Home::new();
    home.put(&Source::Remote, br#"{"managedSourcesBehavior": "merge"}"#);
    home.put(
        &Source::Preferences,
        plist_with("permissions", "null").as_bytes(),
    );
    let source = home.put_fixture(&Source::File, "managed-hooks-only.json");
    assert_connect_blocked(&home, &[HookBlock::ManagedHooksOnly { source }]);
}

/// Claude Code reads an empty managed file as `{}`: not unreadable, and no policy.
#[test]
fn an_empty_managed_file_is_empty_settings() {
    let home = Home::new();
    home.put(&Source::File, b"");
    home.put(&Source::DropIn("10-blank.json"), b"\n");
    let policy = home.claude_code().hook_policy();
    assert!(policy.allows_hooks());
    assert!(policy.unreadable.is_empty());
}

/// The per-user managed preferences win over the device-wide ones.
#[test]
fn per_user_preferences_win_over_device_wide_ones() {
    let home = Home::new();
    let preferences = home.paths.managed_preferences[0]
        .parent()
        .unwrap()
        .to_owned();
    let user = preferences
        .join("someone")
        .join("com.anthropic.claudecode.plist");
    let device = home.paths.managed_preferences[0].clone();
    let mut paths = home.paths.clone();
    paths.managed_preferences = vec![user.clone(), device.clone()];
    let policy = || Integration::claude_code(&paths, None).hook_policy().blocks;
    fs::create_dir_all(user.parent().unwrap()).unwrap();

    fs::write(&device, plist_with("allowManagedHooksOnly", "true")).unwrap();
    fs::write(&user, plist_with("allowManagedHooksOnly", "false")).unwrap();
    assert_eq!(policy(), []);

    fs::write(&device, plist_with("allowManagedHooksOnly", "false")).unwrap();
    fs::write(&user, plist_with("allowManagedHooksOnly", "true")).unwrap();
    assert_eq!(policy(), [HookBlock::ManagedHooksOnly { source: user }]);
}

/// A managed file that cannot be parsed is reported on every verify (Claude Code will not start
/// with it), and logged once per process.
#[test]
fn an_unparseable_managed_file_is_reported() {
    let home = Home::new();
    let broken = home.put(&Source::Preferences, b"<plist><dict><key>x</key>");
    let integration = home.claude_code();
    for _ in 0..2 {
        let health = integration.verify();
        assert_eq!(
            health
                .unreadable_policy
                .iter()
                .map(|(p, _)| p)
                .collect::<Vec<_>>(),
            [&broken]
        );
    }
    let (path, why) = &integration.verify().unreadable_policy[0];
    assert!(
        !super::super::managed::log_once(path, why),
        "already logged by the first verify"
    );
    assert!(super::super::managed::log_once(path, "another reason"));
}
