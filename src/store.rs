//! Graphs by ref. In a Pumpkin checkout a ref is the working tree or a commit of its git
//! repository. Everywhere else, and for names git does not know, it is a published graph.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::{fs, iter};

use crate::calls::CallMap;
use crate::data::{DataError, Index, MASTER, hex};
use crate::graph::Graph;
use crate::query::Graphs;
use crate::{extract, sanitize};
use anyhow::{Context, Error, Result, anyhow, bail};

/// The ref that means the working tree.
pub const LOCAL: &str = "local";

/// Git in the repository `repo`, even inside a hook of another one, and without questions.
fn git_in(repo: &Path) -> Command {
    let mut git = Command::new("git");
    for var in [
        "GIT_DIR",
        "GIT_WORK_TREE",
        "GIT_INDEX_FILE",
        "GIT_OBJECT_DIRECTORY",
    ] {
        git.env_remove(var);
    }
    git.env("GIT_TERMINAL_PROMPT", "0")
        .args(["-c", "log.showSignature=false", "-C"])
        .arg(repo);
    git
}

pub fn git(repo: &Path, args: &[&str]) -> Result<String> {
    let out = git_in(repo).args(args).output().context("running git")?;
    if !out.status.success() {
        bail!(
            "git {} failed: {}",
            args.join(" "),
            String::from_utf8_lossy(&out.stderr).trim()
        );
    }
    Ok(String::from_utf8_lossy(&out.stdout).trim().to_string())
}

pub struct Store {
    /// The Pumpkin checkout to answer about, if there is one.
    checkout: Option<PathBuf>,
    /// The directory of published graphs.
    data: PathBuf,
    /// Graphs built from commits of a checkout, one file per commit.
    built: PathBuf,
    /// Whether answers have comments and descriptions.
    docs: bool,
}

/// A name a graph can be asked for by.
struct Version {
    name: String,
    commit: String,
    date: String,
}

impl Store {
    /// The graphs of the checkout `dir` is in and the published ones in `cache`, or only those
    /// in `data` if that is given.
    pub fn new(dir: &Path, cache: &Path, data: Option<&str>, docs: bool) -> Self {
        Self {
            checkout: if data.is_none() {
                checkout(dir).ok()
            } else {
                None
            },
            data: data.map_or_else(|| cache.join("data"), |data| dir.join(data)),
            built: cache.join("graphs"),
            docs,
        }
    }

    fn find(&self, spec: &str) -> Result<Graph> {
        if let Some(repo) = &self.checkout {
            if spec == LOCAL {
                return extract::index(repo)?.seal();
            }
            if let Ok(commit) = commit_of(repo, spec) {
                return self.built(repo, &commit);
            }
        }
        if let Some(index) = self.published()?
            && let Some(file) = index.find(spec)
        {
            return Ok(file.open(&self.data)?);
        }
        let local = self.checkout.iter().map(|_| LOCAL.to_string());
        let known: Vec<String> = local
            .chain(self.versions()?.into_iter().map(|v| v.name))
            .collect();
        if known.is_empty() {
            return Err(self.nothing());
        }
        Err(unknown(spec, &known))
    }

    /// The index of the published graphs, if there are any.
    fn published(&self) -> Result<Option<Index>, DataError> {
        match Index::open(&self.data) {
            Err(DataError::Missing(_)) => Ok(None),
            index => index.map(Some),
        }
    }

    /// The error when there is no graph at all.
    fn nothing(&self) -> Error {
        let missing = DataError::Missing(self.data.clone());
        anyhow!(
            "{missing}: run `pumpkin-codegraph fetch`, or start pumpkin-codegraph in a Pumpkin checkout"
        )
    }

    /// The graph of a commit of `repo`, built on first use.
    pub fn built(&self, repo: &Path, commit: &str) -> Result<Graph> {
        let file = self.built.join(format!("{commit}.json.gz"));
        if let Ok(graph) = Graph::load(&file) {
            return Ok(graph);
        }
        let graph = index(repo, commit)?;
        graph.save(&file)?;
        Ok(graph)
    }

    /// The names of graphs: those of the checkout first, then the published ones it lacks.
    fn versions(&self) -> Result<Vec<Version>> {
        let mut out: Vec<Version> = Vec::new();
        if let Some(repo) = &self.checkout {
            let tags = release_tags(repo)?;
            let newest_first = tags.iter().rev().map(String::as_str);
            for name in iter::once(MASTER).chain(newest_first) {
                let found = git(repo, &["log", "-1", "--format=%H %cs", name, "--"]);
                if let Some((commit, date)) = found.as_deref().ok().and_then(|f| f.split_once(' '))
                {
                    out.push(Version {
                        name: name.to_string(),
                        commit: commit.to_string(),
                        date: date.to_string(),
                    });
                }
            }
        }
        let published = self.published()?;
        for (name, graph) in published.iter().flat_map(Index::versions) {
            if !out.iter().any(|v| v.name == name) {
                out.push(Version {
                    name: name.to_string(),
                    commit: graph.commit.clone(),
                    date: graph.commit_date.clone(),
                });
            }
        }
        Ok(out)
    }
}

impl Graphs for Store {
    fn refs(&self) -> Result<String> {
        let mut out = String::new();
        if self.checkout.is_some() {
            out.push_str("local  the working tree of this checkout (used when no ref is given)\n");
        }
        for v in self.versions()? {
            let _ = writeln!(out, "{}  {:.12}  {:.10}", v.name, v.commit, v.date);
        }
        if self.checkout.is_some() {
            out.push_str("Any other git ref of this checkout works too.\n");
        } else if out.is_empty() {
            return Err(self.nothing());
        }
        Ok(out)
    }

    fn default_ref(&self) -> &'static str {
        if self.checkout.is_some() {
            LOCAL
        } else {
            MASTER
        }
    }

    fn open(&self, spec: &str) -> Result<Arc<Graph>> {
        self.find(spec).map(Arc::new)
    }

    /// Nothing is compiled here, so only published versions have one. For the working tree it is
    /// the one of `master`, and the answer says whether that is the same code.
    fn calls(&self, spec: &str) -> Result<Arc<CallMap>> {
        let spec = if spec == LOCAL { MASTER } else { spec };
        let index = self.published()?.ok_or_else(|| self.nothing())?;
        let Some(file) = index.find(spec) else {
            let known: Vec<String> = index.versions().map(|(name, _)| name.to_string()).collect();
            return Err(unknown(spec, &known));
        };
        let map = file.open_calls(&self.data)?;
        map.map(Arc::new).ok_or_else(|| index.no_calls(spec))
    }

    fn docs(&self) -> bool {
        self.docs
    }
}

/// The error for a name that is none of the `known` ones.
pub fn unknown(spec: &str, known: &[String]) -> Error {
    let known = known.join(", ");
    anyhow!("`{spec}` is not a version pumpkin-codegraph has here: {known}")
}

/// The release tags of Pumpkin in `repo`, oldest first. What `git tag` prints depends on the
/// settings of the user.
pub fn release_tags(repo: &Path) -> Result<Vec<String>> {
    let list = "for-each-ref --sort=version:refname --format=%(refname:strip=2) refs/tags/[0-9]*";
    let list: Vec<&str> = list.split(' ').collect();
    Ok(git(repo, &list)?.lines().map(str::to_string).collect())
}

/// The Pumpkin checkout `dir` is in.
pub fn checkout(dir: &Path) -> Result<PathBuf> {
    if let Ok(root) = git(dir, &["rev-parse", "--show-toplevel"]) {
        let root = PathBuf::from(root);
        if root.join("crates/pumpkin-protocol").is_dir() {
            return Ok(root);
        }
    }
    bail!("run this inside a Pumpkin checkout");
}

/// Builds the graph of the commit `spec` names in `repo`.
pub fn index(repo: &Path, spec: &str) -> Result<Graph> {
    let commit = commit_of(repo, spec)?;
    let files = tempfile::tempdir()?;
    unpack(repo, &commit, files.path())?;
    let mut graph = extract::index(files.path())?;
    // Git knows only the commit of a submodule, not its files.
    for entry in git(repo, &["ls-tree", "-r", &commit])?.lines() {
        if let Some((_, path)) = entry.split_once('\t')
            && entry.starts_with("160000")
        {
            let path = sanitize::line(path);
            let warning = format!("{path} is a git submodule and is not in this graph");
            graph.warnings.push(warning);
        }
    }
    let date = git(repo, &["log", "-1", "--format=%cI", &commit])?;
    // Newer versions of git write `Z` for this zone, and the date is part of the sum.
    let date = date.replace('Z', "+00:00");
    graph.meta.insert("commit".into(), commit);
    graph.meta.insert("commit_date".into(), date);
    graph.seal()
}

/// The commit a tag, a branch or any other git revision names in `repo`.
fn commit_of(repo: &Path, spec: &str) -> Result<String> {
    let commit = format!("{spec}^{{commit}}");
    match git(repo, &["rev-parse", "--verify", "--quiet", &commit]) {
        Ok(commit) if hex(&commit, 40) => Ok(commit),
        _ => bail!("`{spec}` is not a git ref here; use a tag, a branch or a commit"),
    }
}

/// Writes the files of `commit` to the empty directory `dir`. The working tree and the
/// repository are left alone.
pub fn unpack(repo: &Path, commit: &str, dir: &Path) -> Result<()> {
    let mut archive = git_in(repo)
        .args(["archive", commit])
        .stdout(Stdio::piped())
        .spawn()
        .context("running git")?;
    // Without `-f` some versions of tar read a tape drive.
    let unpacked = Command::new("tar")
        .args(["-x", "-f", "-", "-C"])
        .arg(dir)
        .stdin(archive.stdout.take().context("no output from git")?)
        .status()
        .context("running tar")?;
    if !(archive.wait()?.success() && unpacked.success()) {
        bail!("could not read the files of {commit}");
    }
    remove_links(dir)
}

/// Removes symbolic links, which could lead a reader out of `dir`.
fn remove_links(dir: &Path) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            fs::remove_file(entry.path())?;
        } else if kind.is_dir() {
            remove_links(&entry.path())?;
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::fs::File;
    use std::io::Read;

    use flate2::read::GzDecoder;

    use super::*;
    use crate::graph::sha256;
    use crate::tests::{self, Sandbox};

    #[test]
    fn the_same_commit_gives_the_same_sum() -> Result<()> {
        let sandbox = Sandbox::new()?;
        let repo = sandbox.path("pumpkin");
        let commit = sandbox.git(&["rev-parse", "HEAD"])?;
        let first = index(&repo, &commit)?;
        assert_eq!(index(&repo, "HEAD")?.sha256, first.sha256);

        let file = sandbox.path("graph.json.gz");
        first.save(&file)?;
        let mut json = Vec::new();
        GzDecoder::new(File::open(&file)?).read_to_end(&mut json)?;
        assert_eq!(sha256(&json), first.sha256, "the sum is over the JSON");
        assert!(
            String::from_utf8(json)?.contains(r#""data":{"crate":"pumpkin_core","path":"#),
            "maps are sorted"
        );

        let loaded = Graph::load(&file)?;
        assert_eq!(loaded.sha256, first.sha256);
        assert_eq!(loaded.meta["commit"], commit);
        Ok(())
    }

    #[test]
    fn the_version_and_the_settings_of_git_do_not_matter() -> Result<()> {
        let sandbox = Sandbox::new()?;
        let tree = sandbox.git(&["write-tree"])?;
        let who = "test <test@example.com> 1767323045 +0000";
        let signature = "-----BEGIN PGP SIGNATURE-----\n \n AA==\n -----END PGP SIGNATURE-----";
        let commit = sandbox.path("commit");
        fs::write(
            &commit,
            format!(
                "tree {tree}\nauthor {who}\ncommitter {who}\ngpgsig {signature}\n\nfeat: signed\n"
            ),
        )?;
        let commit = commit.to_string_lossy();
        let commit = sandbox.git(&["hash-object", "-t", "commit", "-w", &commit])?;
        sandbox.git(&["config", "log.showSignature", "true"])?;
        let graph = index(&sandbox.path("pumpkin"), &commit)?;
        // Newer versions print `Z` for this zone.
        assert_eq!(graph.meta["commit_date"], "2026-01-02T03:04:05+00:00");
        Ok(())
    }

    #[test]
    fn a_file_that_cannot_be_parsed_is_named_the_same_way_every_time() -> Result<()> {
        let sandbox = Sandbox::new()?;
        let repo = sandbox.path("pumpkin");
        let wit = "crates/pumpkin-plugin-wit/v0.2";
        let code = "crates/pumpkin-core/src/world/mod.rs";
        fs::write(repo.join(wit).join("player.wit"), "interface {")?;
        fs::write(repo.join(code), "fn broken( {")?;
        sandbox.commit("feat: broken")?;
        let graph = index(&repo, "HEAD")?;
        let [first, second] = &graph.warnings[..] else {
            bail!("{:?}", graph.warnings);
        };
        assert!(first.starts_with(&format!("{code}: ")), "{first}");
        assert!(second.starts_with("WIT v0.2 did not load: "), "{second}");
        // Windows writes a path in another way.
        assert!(!second.contains(['/', '\\']), "{second}");
        assert_eq!(index(&repo, "HEAD")?.sha256, graph.sha256);
        Ok(())
    }

    #[test]
    fn hidden_files_are_not_read() -> Result<()> {
        let dir = tempfile::tempdir()?;
        tests::fixture(dir.path())?;
        let json = || anyhow::Ok(serde_json::to_string(&extract::index(dir.path())?)?);
        let clean = json()?;
        // macOS keeps attributes in such files on a disk that has no place for them.
        let world = dir.path().join("crates/pumpkin-core/src/world");
        fs::write(world.join("._mod.rs"), b"\x00\x05\x16\x07\xb0")?;
        assert_eq!(json()?, clean);
        Ok(())
    }

    #[test]
    fn index_writes_the_graph_and_prints_its_sum() -> Result<()> {
        let sandbox = Sandbox::new()?;
        let commit = sandbox.git(&["rev-parse", "HEAD"])?;
        let build = ["index", "--commit", "HEAD"];
        let printed = sandbox.run(
            "pumpkin",
            &[&build[..], &["--out", "../out/graph.json.gz"]].concat(),
        )?;
        let stored = Graph::load(&sandbox.path("out/graph.json.gz"))?;
        assert_eq!(printed, format!("{}  {commit}\n", stored.sha256));
        assert_eq!(sandbox.run("pumpkin", &build)?, printed);
        let error = sandbox.fail("elsewhere", &build)?;
        assert_eq!(error, "run this inside a Pumpkin checkout");
        Ok(())
    }

    #[cfg(unix)]
    #[test]
    fn a_commit_is_read_without_links_and_names_its_submodules() -> Result<()> {
        let sandbox = Sandbox::new()?;
        let repo = sandbox.path("pumpkin");
        let first = sandbox.git(&["rev-parse", "HEAD"])?;
        let outside = sandbox.path("elsewhere");
        fs::write(outside.join("other.rs"), "pub fn not_in_the_commit() {}")?;
        std::os::unix::fs::symlink(&outside, repo.join("crates/link"))?;
        sandbox.git(&["add", "--all"])?;
        let wit = "crates/pumpkin-plugin-wit";
        sandbox.git(&["rm", "-r", "--cached", "--quiet", wit])?;
        let submodule = format!("160000,{first},{wit}");
        sandbox.git(&["update-index", "--add", "--cacheinfo", &submodule])?;
        sandbox.commit_staged("a link and a submodule")?;

        let graph = index(&repo, "HEAD")?;
        let linked: Vec<&str> = graph
            .nodes
            .iter()
            .filter(|n| n.name == "not_in_the_commit")
            .map(|n| n.key.as_str())
            .collect();
        assert_eq!(linked, [""; 0]);
        assert_eq!(
            graph.warnings,
            ["crates/pumpkin-plugin-wit is a git submodule and is not in this graph"]
        );
        Ok(())
    }

    #[test]
    fn line_endings_do_not_change_the_graph() -> Result<()> {
        let (unix, windows) = (tempfile::tempdir()?, tempfile::tempdir()?);
        tests::fixture(unix.path())?;
        for (path, text) in tests::FILES {
            let full = windows.path().join(path);
            fs::create_dir_all(full.parent().context("no parent")?)?;
            fs::write(full, text.replace('\n', "\r\n"))?;
        }
        let json = |dir: &Path| anyhow::Ok(serde_json::to_string(&extract::index(dir)?)?);
        assert_eq!(json(windows.path())?, json(unix.path())?);
        Ok(())
    }

    #[test]
    fn refs_cannot_be_git_options() -> Result<()> {
        let sandbox = Sandbox::new()?;
        let repo = sandbox.path("pumpkin");
        for spec in [
            "",
            "-h",
            "--help",
            "--output=stolen",
            "HEAD HEAD",
            "HEAD\n",
            "HEAD..HEAD",
            "^HEAD",
            "HEAD:assets/packets.json",
            "../../etc/passwd",
        ] {
            let refused = index(&repo, spec);
            let message = refused.err().context(format!("{spec:?} was accepted"))?;
            assert!(
                message.to_string().contains("is not a git ref"),
                "{message}"
            );
        }
        assert!(!repo.join("stolen").exists());
        Ok(())
    }

    #[test]
    fn published_graphs_answer_outside_a_checkout() -> Result<()> {
        let sandbox = Sandbox::new()?;
        let ask = ["fires", "PlayerInteractEvent"];
        for command in [&ask[..], &["refs"]] {
            let error = sandbox.fail("elsewhere", command)?;
            assert!(error.contains("run `pumpkin-codegraph fetch`"), "{error}");
        }

        let release = sandbox.git(&["rev-parse", "HEAD"])?;
        sandbox.git(&["tag", "1.0.0"])?;
        fs::write(sandbox.path("pumpkin/crates/pumpkin-core/src/lib.rs"), "")?;
        let master = sandbox.commit("feat: second (#2)")?;
        sandbox.run("pumpkin", &["update", "../data"])?;

        let data = ["--data", "../data"];
        let answer = sandbox.run("elsewhere", &[&ask[..], &data].concat())?;
        assert!(answer.contains("fires on: java and bedrock"), "{answer}");
        let date = sandbox.git(&["log", "-1", "--format=%cs"])?;
        assert_eq!(
            sandbox.run("elsewhere", &[&["refs"][..], &data].concat())?,
            format!(
                "master  {}  {date}\n1.0.0  {}  {date}\n",
                &master[..12],
                &release[..12]
            )
        );
        for known in ["master", "1.0.0", &master, &release[..7]] {
            sandbox.run("elsewhere", &[&ask[..], &data, &["--ref", known]].concat())?;
        }
        for unknown in ["local", "2.0.0", "HEAD", "../1.0.0", &release[..6]] {
            let error = sandbox.fail(
                "elsewhere",
                &[&ask[..], &data, &["--ref", unknown]].concat(),
            )?;
            assert_eq!(
                error,
                format!("`{unknown}` is not a version pumpkin-codegraph has here: master, 1.0.0")
            );
        }
        Ok(())
    }

    #[test]
    fn graphs_of_another_version_ask_for_an_update() -> Result<()> {
        let sandbox = Sandbox::new()?;
        sandbox.run("pumpkin", &["update", "../data"])?;
        let index = sandbox.path("data/index.json");
        let schema = format!("\"schema\": \"{}\"", crate::graph::SCHEMA_VERSION);
        let old = fs::read_to_string(&index)?.replacen(&schema, "\"schema\": \"1\"", 1);
        fs::write(&index, old)?;
        let error = sandbox.fail("elsewhere", &["refs", "--data", "../data"])?;
        assert!(error.contains("have schema 1"), "{error}");
        assert!(
            error.ends_with("update pumpkin-codegraph or run `pumpkin-codegraph fetch` again"),
            "{error}"
        );
        Ok(())
    }

    #[test]
    fn a_checkout_answers_about_its_own_commits() -> Result<()> {
        let sandbox = Sandbox::new()?;
        let first = sandbox.git(&["rev-parse", "HEAD"])?;
        let ask = ["fires", "PlayerInteractEvent"];
        let fire = "crates/pumpkin-core/src/net/bedrock/play/inventory_action.rs";
        fs::write(sandbox.path("pumpkin").join(fire), "")?;

        // The working tree has the change, the commit does not.
        assert!(
            sandbox
                .run("pumpkin", &ask)?
                .contains("fires on: java only")
        );
        let head = [&ask[..], &["--ref", "HEAD"]].concat();
        assert!(
            sandbox
                .run("pumpkin", &head)?
                .contains("fires on: java and bedrock")
        );
        assert!(
            sandbox
                .path("cache/graphs")
                .join(format!("{first}.json.gz"))
                .exists()
        );

        let refs = sandbox.run("pumpkin", &["refs"])?;
        assert!(refs.starts_with("local  the working tree"), "{refs}");
        assert_eq!(
            sandbox.fail("pumpkin", &[&ask[..], &["--ref", "nope"]].concat())?,
            "`nope` is not a version pumpkin-codegraph has here: local, master"
        );
        assert!(
            refs.contains(&format!("master  {}  ", &first[..12])),
            "{refs}"
        );
        Ok(())
    }
}
