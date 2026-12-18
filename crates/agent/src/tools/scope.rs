//! `search` takes `read_range`'s `path` as a scope. The model passes it on
//! its own. The schema shown to the model stays as it is.
use super::*;

/// The file or directory a search is limited to. `.` and `./` mean no limit.
pub(super) fn of(a: &Value) -> Option<&str> {
    let path = a["path"].as_str()?;
    let path = path
        .strip_prefix("./")
        .unwrap_or(path)
        .trim_end_matches('/');
    (!path.is_empty() && path != ".").then_some(path)
}

/// A scope names one file exactly or every path below a directory.
pub(super) fn holds(scope: Option<&str>, path: &str) -> bool {
    scope.is_none_or(|s| {
        path.strip_prefix(s)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    })
}

/// An unknown scope is feedback for the model, not an empty result.
pub(super) fn check(s: &State, scope: Option<&str>) -> Result<()> {
    ensure!(
        scope.is_none() || s.tree.keys().any(|p| holds(scope, p)),
        "unknown path, use list_files"
    );
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn setup(test: &str, repo_tools: bool) -> (Objects, State, Policy) {
        let dir = std::env::temp_dir().join(format!(
            "search-scope-{test}-{}-{}-{repo_tools}",
            std::process::id(),
            stamp()
        ));
        let obj = Objects(dir.join("objects"));
        fs::create_dir_all(&obj.0).unwrap();
        let mut s = State {
            repo_tools,
            ..Default::default()
        };
        for (path, text) in [
            ("archive.txt", "release ID 1\n"),
            ("archive.txt.bak", "release ID 2\n"),
            ("src/a.rs", "release ID 3\n"),
            ("src2/b.rs", "release ID 4\n"),
        ] {
            s.tree.insert(path.into(), obj.put(text).unwrap());
        }
        let policy = Policy {
            repo_tools,
            ..Default::default()
        };
        (obj, s, policy)
    }

    fn search(obj: &Objects, s: &State, policy: &Policy, args: Value) -> Result<String> {
        let call = Call {
            name: "search".into(),
            arguments: args.to_string(),
            ..Default::default()
        };
        let a = policy.validate(s, &call)?;
        let out = read(obj, s, "search", &a)?;
        Ok(out["preview"]
            .as_str()
            .or(out["hits"].as_str())
            .unwrap()
            .to_string())
    }

    #[test]
    fn path_limits_search_in_both_modes() {
        for repo_tools in [false, true] {
            let (obj, s, policy) = setup("limit", repo_tools);
            let hits =
                |path: &str| search(&obj, &s, &policy, json!({"query":"release ID","path":path}));
            let file = hits("archive.txt").unwrap();
            assert!(
                file.contains("release ID 1") && !file.contains("release ID 2"),
                "{file}"
            );
            for dir in ["src", "src/", "./src"] {
                let below = hits(dir).unwrap();
                assert!(
                    below.contains("release ID 3") && !below.contains("release ID 4"),
                    "{below}"
                );
            }
            let all = hits(".").unwrap();
            assert!(
                (1..=4).all(|n| all.contains(&format!("release ID {n}"))),
                "{all}"
            );
            let missing = hits("archive").unwrap_err().to_string();
            assert_eq!(missing, "unknown path, use list_files");
        }
    }

    #[test]
    fn other_unknown_arguments_stay_refused() {
        for repo_tools in [false, true] {
            let (_, s, policy) = setup("refuse", repo_tools);
            let refused = |name: &str, args: Value| {
                let call = Call {
                    name: name.into(),
                    arguments: args.to_string(),
                    ..Default::default()
                };
                policy.validate(&s, &call).unwrap_err().to_string()
            };
            assert_eq!(
                refused("search", json!({"query":"x","file":"a"})),
                "unexpected argument file"
            );
            assert_eq!(
                refused("search", json!({"query":"x","path":1})),
                "expected string"
            );
            assert_eq!(
                refused("list_files", json!({"path":"src"})),
                "unexpected argument path"
            );
        }
    }
}
