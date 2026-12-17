//! Options, withdrawn rights and the `catalog` command.
use super::*;

#[derive(Default, Clone)]
pub struct Setup {
    mode: Option<String>,
    cache: Option<String>,
    k: Option<usize>,
    budget: Option<usize>,
    catalog: Option<PathBuf>,
    assets: Option<PathBuf>,
    bundle: Option<PathBuf>,
}

impl Setup {
    /// Returns false for an option that is not about routing.
    pub fn option<'a>(
        &mut self,
        key: &str,
        val: &mut dyn FnMut() -> Result<&'a str>,
    ) -> Result<bool> {
        match key {
            "--tool-routing" => self.mode = Some(val()?.into()),
            "--tool-cache" => self.cache = Some(val()?.into()),
            "--tool-k" => self.k = Some(val()?.parse()?),
            "--tool-budget" => self.budget = Some(val()?.parse()?),
            "--tool-catalog" => self.catalog = Some(val()?.into()),
            "--tool-assets" => self.assets = Some(val()?.into()),
            "--tool-bundle" => self.bundle = Some(val()?.into()),
            _ => return Ok(false),
        }
        Ok(true)
    }
}

impl Shared {
    pub fn open(setup: &Setup, policy: &Policy) -> Result<Self> {
        let mode = setup.mode.as_deref().unwrap_or("off");
        if mode == "off" {
            ensure!(
                setup.cache.is_none() && setup.catalog.is_none() && setup.bundle.is_none(),
                "tool options need --tool-routing"
            );
            return Ok(Self::default());
        }
        ensure!(
            !policy.remote && policy.role.is_none(),
            "--tool-routing needs local tools"
        );
        // `shadow` observes and leaves today's tools alone. `shadow:bm25` observes
        // next to an active variant.
        let (active, shadow) = match mode.split_once(':') {
            None if mode == "shadow" => ("fixed", true),
            Some(("shadow", active)) => (active, true),
            None => (mode, false),
            Some(_) => bail!("unknown tool routing mode {mode}"),
        };
        let show = match active {
            "fixed" if shadow => Show::Fixed,
            "core" => Show::Core,
            "all" => Show::All,
            "off" => bail!("use shadow without a second mode"),
            name => Show::Ranked(Mode::parse(name)?),
        };
        let assets = setup
            .assets
            .clone()
            .or_else(|| std::env::var_os("AMD_DECISION_ASSETS").map(Into::into));
        let cache = match setup.cache.as_deref().unwrap_or("k2") {
            "k0" => Cache::Static,
            "k1" => Cache::Step,
            "k2" => Cache::Task,
            "k3" => Cache::Handle,
            "mixed" => Cache::Mixed,
            other => bail!("unknown tool cache strategy {other}"),
        };
        ensure!(
            cache != Cache::Static || !matches!(show, Show::Ranked(_)),
            "k0 shows the whole catalog, use --tool-routing all"
        );
        let limits = Limits {
            k: setup.k.unwrap_or(5),
            budget: setup.budget.unwrap_or(2048),
        };
        ensure!(
            limits.k <= 64 && limits.budget <= 65536,
            "invalid tool limits"
        );
        let mut r = Router {
            show,
            shadow: None,
            cache,
            limits,
            registry: Registry::default(),
            ranker: Ranker::default(),
            handles: Handles::default(),
            servers: vec![],
            sources: BTreeSet::new(),
            chosen: BTreeMap::new(),
            pinned: BTreeSet::new(),
            fixed: vec![],
            visible: BTreeMap::new(),
            tools: None,
            access: Access::default(),
            revoked: BTreeSet::new(),
            policy_rev: 0,
            turn: 0,
            expansions: 0,
            searched: BTreeSet::new(),
            found: BTreeSet::new(),
            handed: false,
            executed: HashMap::new(),
            question: None,
            chosen_for: json!("none"),
            marks: BTreeSet::new(),
            previous: None,
        };
        if let Some(dir) = &setup.bundle {
            r.ranker.bundle(dir);
        }
        if let Show::Ranked(Mode::Adaptive) = show {
            let active = r.ranker.head().is_some_and(|h| h.active());
            if r.ranker.head().is_some() && !active {
                bail!("this bundle is for observation only, use --tool-routing shadow:hybrid");
            }
        }
        if shadow {
            r.shadow = Some(match (r.ranker.head(), &assets) {
                (Some(_), Some(_)) => Mode::Adaptive,
                (_, Some(_)) => Mode::Hybrid,
                _ => Mode::Bm25,
            });
        }
        // Weights are read only for a mode that uses them, on a thread of their own.
        let encoder = |m: &Mode| !matches!(m, Mode::Off | Mode::Bm25);
        let ranked = match show {
            Show::Ranked(m) => Some(m),
            _ => None,
        };
        if let Some(dir) = assets
            && ranked.iter().chain(&r.shadow).any(encoder)
        {
            r.ranker.encoder(Some(dir))?;
        }
        if let Some(path) = &setup.catalog {
            for server in ::routing::catalog::Catalog::read(path)?.servers {
                ensure!(
                    !server.name.starts_with("mcp.") && server.name != "native",
                    "reserved source name"
                );
                r.registry.replace(&server.name, server.tools.clone())?;
                r.sources.insert(server.name.clone());
                r.servers.push(server);
            }
        }
        Ok(Self(Some(Arc::new(Mutex::new(r)))))
    }
}

fn marks(cancel: &Path) -> PathBuf {
    cancel.with_file_name("revoked.json")
}
/// IDs or sources another process withdrew. An unreadable list withdraws everything foreign.
pub fn revoked(cancel: &Path) -> BTreeSet<String> {
    match fs::read(marks(cancel)) {
        Ok(bytes) => {
            serde_json::from_slice(&bytes).unwrap_or_else(|_| BTreeSet::from(["*".into()]))
        }
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => BTreeSet::new(),
        Err(_) => BTreeSet::from(["*".into()]),
    }
}

/// `agent catalog list|explain|search|diagnose|revoke|allow`. No model and no session writer.
pub fn catalog(root: &Path, session: &str, task: &str, opts: &Options) -> Result<()> {
    let (op, arg) = task.split_once(' ').unwrap_or((task, ""));
    let cancel = session::place(root, session)?.join("cancel");
    let show = |v: Value| -> Result<()> {
        println!("{}", json!({"schema":1,"session":session,"data":v}));
        Ok(())
    };
    if matches!(op, "revoke" | "allow") {
        ensure!(
            !arg.trim().is_empty(),
            "use catalog {op} SOURCE or SOURCE/TOOL"
        );
        ensure!(cancel.parent().is_some_and(Path::is_dir), "missing session");
        let mut list = revoked(&cancel);
        if op == "revoke" {
            list.insert(arg.trim().into());
        } else {
            list.remove(arg.trim());
        }
        let file = marks(&cancel);
        let part = file.with_extension(format!("{}.part", std::process::id()));
        fs::write(&part, serde_json::to_vec(&list)?)?;
        fs::rename(part, file)?;
        return show(json!({"withdrawn":list}));
    }
    let route = if opts.policy.route.on() {
        opts.policy.route.clone()
    } else {
        let setup = Setup {
            mode: Some("bm25".into()),
            ..Default::default()
        };
        Shared::open(&setup, &opts.policy)?
    };
    let mut r = route.0.as_ref().unwrap().lock().unwrap();
    r.revoked = revoked(&cancel);
    let mut s = State::default();
    let config = json!({});
    s.turn = 1;
    if !arg.is_empty() {
        s.messages.push(json!({"role":"user","content":arg}));
    }
    let event = r.refresh(&opts.policy, &s, &config, 0)?;
    let snap = r.registry.snapshot();
    let row = |r: &Router, e: &Entry| {
        json!({"id":e.id(),"name":e.alias(),"source":e.namespace,"contract":e.hash,
            "effects":e.effects,"tokens":e.estimate(),"visible":r.visible.contains_key(&e.alias()),
            "allowed":r.denied(e).is_ok(),"why_not":r.denied(e).err().map(|e|e.to_string())})
    };
    show(match op {
        "" | "list" => json!({"catalog_rev":snap.rev,"catalog":snap.hash,
            "tools":snap.entries.values().filter(|e|e.id().contains(arg)).map(|e|row(&r,e)).collect::<Vec<_>>()}),
        "explain" => {
            let e = snap
                .get(arg)
                .or_else(|| snap.by_alias(arg))
                .context("unknown tool")?;
            let mut v = row(&r, e);
            v["function"] = e.function();
            v["unchecked_keywords"] = json!(e.unchecked);
            v["requires"] = json!(e.requires);
            v["manual"] = json!(e.manual);
            v
        }
        "search" => {
            ensure!(!arg.is_empty(), "missing text");
            r.find("catalog", &json!({"query":arg}))?.0
        }
        "diagnose" => {
            ensure!(!arg.is_empty(), "missing text");
            let mode = match (r.show, r.shadow) {
                (Show::Ranked(m), _) | (_, Some(m)) => m,
                _ => Mode::Bm25,
            };
            let access = r.access.clone();
            let ranking = r.ranker.rank(&snap, &access, arg, mode);
            json!({"route":event,"used":ranking.used,"fallback":ranking.fallback,
                "ranked":ranking.tools.iter().take(12).filter_map(|t| {
                    let mut v = row(&r, snap.get(&t.id)?);
                    v["bm25"] = json!(t.bm25);
                    v["cosine"] = json!(t.cosine);
                    v["fused"] = json!(t.fused);
                    v["probability"] = json!(t.probability);
                    Some(v)
                }).collect::<Vec<_>>()})
        }
        _ => bail!("use catalog list, explain, search, diagnose, revoke or allow"),
    })
}
