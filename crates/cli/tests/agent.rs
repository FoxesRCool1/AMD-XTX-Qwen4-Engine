use serde_json::{Value, json};
use std::fs;
use std::path::PathBuf;
use std::process::Command;

struct Rig(PathBuf);
impl Rig {
    fn new(name: &str) -> Self {
        let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("{}-{name}", std::process::id()));
        fs::create_dir_all(dir.join("work")).unwrap();
        fs::write(dir.join("work/file.py"), "before\n").unwrap();
        fs::write(dir.join("work/.env"), "sensitive").unwrap();
        std::os::unix::fs::symlink("../other", dir.join("work/link.py")).unwrap();
        Self(dir)
    }
    fn request(&self, cmd: &[&str], ok: bool) -> Value {
        let p = Command::new(env!("CARGO_BIN_EXE_crimson"))
            .args(["agent"])
            .args(cmd)
            .args(["--json", "--workspace"])
            .arg(self.0.join("work"))
            .env("AMD_AGENT_HOME", self.0.join("home"))
            .output()
            .unwrap();
        assert_eq!(
            p.status.success(),
            ok,
            "{:?} {}",
            cmd,
            String::from_utf8_lossy(&p.stderr)
        );
        if ok {
            serde_json::from_slice(&p.stdout).unwrap()
        } else {
            Value::Null
        }
    }
    fn run(&self, calls: Vec<Value>, ok: bool) -> Value {
        let path = self.0.join("replay");
        let mut list = vec![];
        if !calls.is_empty() {
            list.push(json!({"choices":[{"message":{"tool_calls":calls},"finish_reason":"tool_calls"}],"usage":{"completion_tokens":2}}));
        }
        list.push(json!({"choices":[{"message":{"content":"done","reasoning_content":"NEVER_PERSIST"},"finish_reason":"stop"}],"usage":{"completion_tokens":1}}));
        fs::write(&path, json!(list).to_string()).unwrap();
        self.request(
            &[
                "run",
                "--replay",
                path.to_str().unwrap(),
                "--mode",
                "isolated-edit",
                "fix it",
            ],
            ok,
        )
    }
}
impl Drop for Rig {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}
fn tool(id: &str, name: &str, a: Value) -> Value {
    json!({"id":id,"function":{"name":name,"arguments":a.to_string()}})
}
fn patch(path: &str) -> Value {
    tool(
        "c",
        "apply_patch",
        json!({"path":path,"version":"new","old":"","new":"ok\n"}),
    )
}
#[test]
fn isolated_and_recoverable() {
    let r = Rig::new("recover");
    let data = r.run(vec![patch("added.py")], true);
    assert!(data["data"]["diff"].as_str().unwrap().contains("+ok"));
    assert!(!r.0.join("work/added.py").exists());
    let old = data["commit"].to_string();
    r.request(&["fork", "other"], true);
    r.request(&["pin", "use Vulkan"], true);
    r.run(vec![patch("branch.py")], true);
    r.request(&["switch", "main"], true);
    assert!(!r.request(&["diff"], true).to_string().contains("branch.py"));
    assert_eq!(
        r.request(&["merge", "other"], true)["data"]["preview"][0],
        "use Vulkan"
    );
    r.request(&["restore", &old], true);
    let recall = r.request(&["recall"], true);
    assert!(!recall.to_string().contains("NEVER_PERSIST"));
    assert_eq!(recall["data"]["messages"][2]["tool_call_id"], "c");
    fs::write(r.0.join("work/added.py"), "concurrent").unwrap();
    r.request(&["apply", "added.py"], false);
    assert_eq!(
        fs::read_to_string(r.0.join("work/added.py")).unwrap(),
        "concurrent"
    );
}
#[test]
fn validate_whole_response_before_edit() {
    let r = Rig::new("schema");
    r.run(
        vec![patch("added.py"), tool("bad", "terminal", json!({}))],
        false,
    );
    assert_eq!(r.request(&["diff"], true)["data"]["diff"], "");
    r.run(
        vec![tool("c", "read_range", json!({"path":"x","start":-1}))],
        false,
    );
    for p in [
        "../other.py",
        "/tmp/escape.py",
        "link.py/sub.py",
        ".git/config",
        "keys.pem",
    ] {
        let result = r.run(vec![patch(p)], true);
        if p == "link.py/sub.py" {
            r.request(&["apply", p], false);
        } else {
            assert!(!result["data"]["diff"].as_str().unwrap().contains(p))
        }
    }
}
#[test]
fn five_turns_and_index() {
    let r = Rig::new("index");
    for _ in 0..5 {
        r.run(vec![tool("s", "search", json!({"query":"before"}))], true);
    }
    let status = r.request(&["status"], true);
    let btw = r.request(&["btw", "Hast du das getestet?"], true);
    assert_eq!(status, btw);
    assert_eq!(status["data"]["counters"]["searches"], 1);
    assert_eq!(status["data"]["counters"]["calls"], 10);
    assert_eq!(status["data"]["result"], "unverified");
}
#[test]
fn attachments_and_bad_input() {
    let r = Rig::new("document");
    let file = r.0.join("doc.md");
    let path = file.to_str().unwrap();
    fs::write(&file, "one").unwrap();
    let a = r.request(&["attach", path], true);
    r.request(&["attach", path], true);
    fs::write(&file, "two").unwrap();
    let b = r.request(&["attach", path], true);
    assert_ne!(a["data"]["id"], b["data"]["id"]);
    assert_eq!(
        r.request(&["recall"], true)["data"]["attachments"]
            .as_array()
            .unwrap()
            .len(),
        2
    );
    let file = r.0.join("broken.pdf");
    fs::write(&file, "not pdf").unwrap();
    r.request(&["attach", file.to_str().unwrap()], false);
}

#[test]
fn stops_on_budget_and_repeated_failure() {
    let r = Rig::new("budget");
    let file = r.0.join("reply.json");
    let completion = json!({"choices":[{"message":{"content":"ok"},"finish_reason":"stop"}],"usage":{"completion_tokens":3}});
    fs::write(&file, json!([completion]).to_string()).unwrap();
    r.request(
        &[
            "run",
            "--replay",
            file.to_str().unwrap(),
            "--tokens",
            "2",
            "inspect",
        ],
        false,
    );
    assert_eq!(r.request(&["diff"], true)["data"]["diff"], "");
    r.run(
        vec![
            tool("a", "read_range", json!({"path":"missing.py"})),
            tool("b", "read_range", json!({"path":"missing.py"})),
        ],
        false,
    );
    assert_eq!(r.request(&["status"], true)["data"]["counters"]["tools"], 2);
}

#[test]
fn rejects_stale_edits_and_mixed_sessions() {
    let r = Rig::new("version");
    let data = r.run(
        vec![tool("a", "read_range", json!({"path":"file.py"}))],
        true,
    );
    let id = data["commit"].to_string();
    let recall = r.request(&["recall", &id], true);
    let read: Value =
        serde_json::from_str(recall["data"]["messages"][2]["content"].as_str().unwrap()).unwrap();
    let edit = tool(
        "p",
        "apply_patch",
        json!({"path":"file.py","version":read["version"],"old":"before","new":"first"}),
    );
    r.run(vec![edit], true);
    let diff = r.request(&["diff"], true)["data"]["diff"].clone();
    assert!(diff.as_str().unwrap().contains("+first"));
    let stale = tool(
        "p2",
        "apply_patch",
        json!({"path":"file.py","version":read["version"],"old":"first","new":"second"}),
    );
    assert_eq!(r.run(vec![stale], true)["data"]["diff"], diff);
    r.request(&["pin", "--session", "other", "fresh"], true);
    assert_eq!(
        r.request(&["diff", "--session", "other"], true)["data"]["diff"],
        ""
    );
    assert_eq!(r.request(&["recall"], true)["data"]["pins"], json!([]));
    fs::write(r.0.join("work/file.py"), "user edit").unwrap();
    r.request(&["apply", "file.py"], false);
    assert_eq!(
        fs::read_to_string(r.0.join("work/file.py")).unwrap(),
        "user edit"
    );
}

#[test]
fn retain_corrections_and_reject_bad_objects() {
    let r = Rig::new("history");
    r.run(vec![], true);
    r.request(&["pin", "keep CPU"], true);
    r.request(&["fork", "other"], true);
    r.request(&["unpin", "keep CPU"], true);
    r.request(&["pin", "use Vulkan"], true);
    r.request(&["switch", "main"], true);
    r.request(&["merge", "other", "0"], false);
    assert_eq!(r.request(&["recall"], true)["data"]["pins"][0], "keep CPU");
    let home = fs::read_dir(r.0.join("home"))
        .unwrap()
        .next()
        .unwrap()
        .unwrap()
        .path();
    // Format 6 packs projections in SQLite. Change only the selected branch's
    // payload, leaving valid JSON under the original key to exercise the digest.
    let db = rusqlite::Connection::open(home.join("default/history.sqlite")).unwrap();
    let changed = db
        .execute(
            "update state_objects set body=cast(replace(cast(body as text), 'keep CPU', 'keep GPU') as blob)
             where key=(select state from events join heads on seq=head where heads.branch='main')
             and instr(body, 'keep CPU') > 0",
            [],
        )
        .unwrap();
    assert_eq!(changed, 1);
    drop(db);
    r.request(&["recall"], false);
}

#[test]
fn dirty_git_snapshot_and_explicit_apply() {
    let r = Rig::new("working-copy");
    let work = r.0.join("work");
    let git = |args: &[&str]| {
        assert!(
            Command::new("/usr/bin/git")
                .current_dir(&work)
                .env_clear()
                .args(args)
                .status()
                .unwrap()
                .success()
        );
    };
    git(&["init", "-q"]);
    git(&["add", "file.py"]);
    fs::write(work.join("file.py"), "dirty changes\n").unwrap();
    fs::write(work.join(".gitignore"), "ignored.py\n").unwrap();
    fs::write(work.join("ignored.py"), "ignored").unwrap();
    fs::write(work.join("config.json"), "private settings").unwrap();
    fs::write(work.join("extra.py"), "new").unwrap();
    r.run(
        vec![
            tool("a", "list_files", json!({})),
            tool("b", "read_range", json!({"path":"file.py"})),
        ],
        true,
    );
    let recall = r.request(&["recall"], true);
    let read = |i: usize| -> Value {
        serde_json::from_str(recall["data"]["messages"][i]["content"].as_str().unwrap()).unwrap()
    };
    assert_eq!(read(2)["preview"], "extra.py\nfile.py");
    assert_eq!(read(3)["preview"], "1: dirty changes");
    r.run(vec![
        tool("a","apply_patch",json!({"path":"file.py","version":read(3)["version"],"old":"changes","new":"edits"})),
        patch("untouched.py")
    ],true);
    assert_eq!(
        fs::read_to_string(work.join("file.py")).unwrap(),
        "dirty changes\n"
    );
    r.request(&["apply", "file.py"], true);
    assert_eq!(
        fs::read_to_string(work.join("file.py")).unwrap(),
        "dirty edits\n"
    );
    assert!(!work.join("untouched.py").exists());
    r.request(&["apply", "untouched.py"], true);
    assert_eq!(
        fs::read_to_string(work.join("untouched.py")).unwrap(),
        "ok\n"
    );
}

#[test]
fn equivalent_reads_reuse_until_the_tree_changes() {
    let r = Rig::new("equivalent");
    let path = "file.py";
    let result = r.run(
        vec![
            tool("a", "read_range", json!({"path":path})),
            tool("b", "read_range", json!({"end":100,"path":path,"start":1})),
            patch("added.py"),
            tool("d", "read_range", json!({"path":path})),
        ],
        true,
    );
    let counters = &result["data"]["status"]["counters"];
    assert_eq!(counters["tools"], 3);
    assert_eq!(counters["reused"], 1);
    let recall = r.request(&["recall"], true);
    let messages = &recall["data"]["messages"];
    let output =
        |i: usize| serde_json::from_str::<Value>(messages[i]["content"].as_str().unwrap()).unwrap();
    assert_eq!(output(2)["version"], output(3)["version"]);
    assert_eq!(output(3)["reused"], true);
    assert_ne!(output(2)["snapshot"], output(5)["snapshot"]);
}

#[test]
fn awkward_files_are_left_out_and_empty_files_show_in_the_diff() {
    use std::os::unix::fs::PermissionsExt;
    let r = Rig::new("awkward");
    let work = r.0.join("work");
    fs::write(work.join("pem.md"), "-----BEGIN PRIVATE KEY-----\n").unwrap();
    fs::write(work.join("binary.txt"), b"a\0b").unwrap();
    fs::write(work.join("latin1.txt"), b"caf\xe9\n").unwrap();
    fs::hard_link(work.join("file.py"), work.join("linked.py")).unwrap();
    let empty = tool(
        "c",
        "apply_patch",
        json!({"path":"empty.py","version":"new","old":"","new":""}),
    );
    let listing = tool("l", "list_files", json!({}));
    let result = r.run(vec![listing, empty], true);
    assert_eq!(result["data"]["diff"], "--- /dev/null\n+++ b/empty.py\n");
    assert_eq!(
        r.request(&["diff"], true)["data"]["diff"],
        result["data"]["diff"]
    );
    let recall = r.request(&["recall"], true);
    let listed: Value =
        serde_json::from_str(recall["data"]["messages"][2]["content"].as_str().unwrap()).unwrap();
    // nothing of the workspace is readable: an empty snapshot, not a refused one
    assert_eq!(listed["preview"], "");
    r.request(&["apply", "empty.py"], true);
    let status = fs::read_to_string("/proc/self/status").unwrap();
    let umask = status
        .lines()
        .find_map(|l| l.strip_prefix("Umask:"))
        .unwrap();
    let umask = u32::from_str_radix(umask.trim(), 8).unwrap();
    let mode = fs::metadata(work.join("empty.py"))
        .unwrap()
        .permissions()
        .mode();
    assert_eq!(mode & 0o777, 0o666 & !umask);
}

#[test]
fn a_failed_run_or_chat_line_leaves_the_session_usable() {
    use std::io::Write;
    use std::process::Stdio;
    let r = Rig::new("usable");
    r.run(vec![], true);
    r.request(&["fork", "other"], true);
    r.request(&["switch", "main"], true);
    let exhausted = r.0.join("exhausted");
    fs::write(&exhausted, "[]").unwrap();
    let replay = exhausted.to_str().unwrap();
    r.request(&["run", "--replay", replay, "again"], false);
    r.request(&["switch", "other"], true);
    r.request(&["switch", "main"], true);
    r.request(&["merge", "main"], true);
    // a fork still needs a completed commit
    r.request(&["fork", "third"], false);

    let mut chat = Command::new(env!("CARGO_BIN_EXE_crimson"))
        .args(["agent", "chat", "--json", "--replay", replay, "--workspace"])
        .arg(r.0.join("work"))
        .env("AMD_AGENT_HOME", r.0.join("home"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    (chat.stdin.take().unwrap())
        .write_all(b"/foo\n/submit\nhello\n/status\n")
        .unwrap();
    let out = chat.wait_with_output().unwrap();
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    let rows: Vec<Value> = String::from_utf8(out.stdout)
        .unwrap()
        .lines()
        .map(|l| serde_json::from_str(l).unwrap())
        .collect();
    assert_eq!(rows.len(), 4);
    let error = rows[0]["error"].as_str().unwrap();
    assert!(error.contains("/foo") && error.contains("/help"));
    assert_eq!(error.lines().count(), 1);
    assert_eq!(rows[1]["error"], "no draft");
    assert_eq!(rows[2]["error"], "replay exhausted");
    assert_eq!(rows[3]["data"]["turn"], 3);
}

#[test]
fn overlapping_reads_return_their_errors_to_the_model() {
    let r = Rig::new("overlap");
    fs::write(r.0.join("work/second.py"), "two\n").unwrap();
    let reads = vec![
        tool("a", "read_range", json!({"path":"missing.py"})),
        tool("b", "read_range", json!({"path":"second.py"})),
    ];
    let path = r.0.join("replay");
    let list = json!([
        {"choices":[{"message":{"tool_calls":reads},"finish_reason":"tool_calls"}],"usage":{"completion_tokens":2}},
        {"choices":[{"message":{"content":"done"},"finish_reason":"stop"}],"usage":{"completion_tokens":1}}
    ]);
    fs::write(&path, list.to_string()).unwrap();
    r.request(
        &[
            "run",
            "--tool-overlap",
            "--replay",
            path.to_str().unwrap(),
            "read both",
        ],
        true,
    );
    let recall = r.request(&["recall"], true);
    let output = |i: usize| -> Value {
        serde_json::from_str(recall["data"]["messages"][i]["content"].as_str().unwrap()).unwrap()
    };
    assert_eq!(output(2)["error"], "unknown path");
    assert_eq!(output(3)["preview"], "1: two");
}
