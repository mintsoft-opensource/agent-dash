use std::collections::HashSet;
use std::fs;
use std::path::{Component, Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

/// Where a deleted skill or agent goes, next to the folder it was in.
const TRASH: &str = "agent-dash-trash";
/// The same folder under the app's first name. v0.0.1 moved deletions here; they are still listed and restored,
/// and nothing new is put in it.
const LEGACY_TRASH: &str = "agent-gui-trash";
const TRASH_FOLDERS: [&str; 2] = [TRASH, LEGACY_TRASH];
const MAX_DESCRIPTION: usize = 400;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    Skill,
    Agent,
}

impl Kind {
    fn folder(self) -> &'static str {
        match self {
            Kind::Skill => "skills",
            Kind::Agent => "agents",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Scope {
    User,
    Project,
    Plugin,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Extension {
    pub id: String,
    /// The agent CLI this entry was found under (`claude`, `codex`, …).
    pub agent: String,
    /// Every agent CLI that loads it: more than one for a skill in a folder several tools share.
    pub used_by: Vec<String>,
    pub kind: Kind,
    pub name: String,
    pub description: Option<String>,
    pub scope: Scope,
    pub owner: String,
    pub path: String,
    pub link_target: Option<String>,
    pub removable: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TrashItem {
    pub id: String,
    pub kind: Kind,
    pub name: String,
    pub owner: String,
    pub deleted_at: u64,
    pub restore_to: String,
    pub restorable: bool,
}

/// A `.claude` folder whose `skills/` and `agents/` can be edited: the user's config folder or a project's.
#[derive(Debug, Clone)]
pub struct Root {
    pub base: PathBuf,
    pub scope: Scope,
    pub owner: String,
}

pub fn roots(config_dir: &Path, project_dirs: &[PathBuf]) -> Vec<Root> {
    let mut seen = HashSet::new();
    let mut roots = Vec::new();
    let mut push = |base: PathBuf, scope: Scope, owner: String| {
        let key = fs::canonicalize(&base).unwrap_or_else(|_| base.clone());
        if seen.insert(key) {
            roots.push(Root { base, scope, owner });
        }
    };
    push(config_dir.to_path_buf(), Scope::User, "user".into());
    for project in project_dirs {
        let owner = project.file_name().map_or_else(
            || project.to_string_lossy().into_owned(),
            |name| name.to_string_lossy().into_owned(),
        );
        push(project.join(".claude"), Scope::Project, owner);
    }
    roots
}

/// Trash folders that exist, under either name: per `.claude` folder something was deleted from.
pub fn trash_dirs(config_dir: &Path, project_dirs: &[PathBuf]) -> Vec<PathBuf> {
    roots(config_dir, project_dirs)
        .into_iter()
        .flat_map(|root| TRASH_FOLDERS.map(|folder| root.base.join(folder)))
        .filter(|dir| dir.is_dir())
        .collect()
}

pub fn list(config_dir: &Path, project_dirs: &[PathBuf]) -> Vec<Extension> {
    let mut items = Vec::new();
    for root in roots(config_dir, project_dirs) {
        collect(&root.base, &root, true, &mut items);
    }
    for (plugin, path) in plugins(config_dir) {
        let root = Root {
            base: path.clone(),
            scope: Scope::Plugin,
            owner: plugin,
        };
        collect(&path, &root, false, &mut items);
    }
    items.sort_by_key(|item| (item.kind as u8, item.name.to_lowercase()));
    items
}

fn collect(base: &Path, root: &Root, removable: bool, items: &mut Vec<Extension>) {
    if let Ok(entries) = fs::read_dir(base.join("skills")) {
        for entry in entries.flatten() {
            let path = entry.path();
            let file_name = entry.file_name().to_string_lossy().into_owned();
            if file_name.starts_with('.') || !path.join("SKILL.md").is_file() {
                continue;
            }
            let meta = fs::read_to_string(path.join("SKILL.md"))
                .map(|text| frontmatter(&text))
                .unwrap_or_default();
            items.push(extension(
                Kind::Skill,
                &path,
                meta.name.unwrap_or(file_name),
                meta.description,
                root,
                removable,
            ));
        }
    }
    let agents = base.join("agents");
    for path in markdown_files(&agents, 2) {
        let fallback = path.file_stem().map(|stem| stem.to_string_lossy().into_owned()).unwrap_or_default();
        let meta = fs::read_to_string(&path).map(|text| frontmatter(&text)).unwrap_or_default();
        items.push(extension(
            Kind::Agent,
            &path,
            meta.name.unwrap_or(fallback),
            meta.description,
            root,
            removable,
        ));
    }
}

fn extension(kind: Kind, path: &Path, name: String, description: Option<String>, root: &Root, removable: bool) -> Extension {
    let link_target = fs::read_link(path).ok().map(|target| target.to_string_lossy().into_owned());
    let path_text = path.to_string_lossy().into_owned();
    Extension {
        id: path_text.clone(),
        agent: crate::providers::claude::ID.to_string(),
        used_by: vec![crate::providers::claude::ID.to_string()],
        kind,
        name,
        description,
        scope: root.scope,
        owner: root.owner.clone(),
        path: path_text,
        link_target,
        removable,
    }
}

/// The skills (`skills/*/SKILL.md`) and agents (`agents/**/*.md`) below `base`, for a tool the app only reads:
/// nothing in the list can be deleted from the app.
pub(crate) fn read_only(base: &Path, agent: &str, scope: Scope, owner: &str) -> Vec<Extension> {
    let root = Root {
        base: base.to_path_buf(),
        scope,
        owner: owner.to_string(),
    };
    let mut items = Vec::new();
    collect(base, &root, false, &mut items);
    for item in &mut items {
        item.agent = agent.to_string();
        item.used_by = vec![agent.to_string()];
    }
    items
}

/// One entry for a tool the app only reads, for definitions that are not a `SKILL.md` or a Markdown agent.
pub(crate) fn entry(
    agent: &str,
    kind: Kind,
    path: &Path,
    name: String,
    description: Option<String>,
    scope: Scope,
    owner: &str,
) -> Extension {
    let root = Root {
        base: PathBuf::new(),
        scope,
        owner: owner.to_string(),
    };
    let mut item = extension(kind, path, name, clip_description(description), &root, false);
    item.agent = agent.to_string();
    item.used_by = vec![agent.to_string()];
    item
}

fn clip_description(description: Option<String>) -> Option<String> {
    let text = description?.split_whitespace().collect::<Vec<_>>().join(" ");
    (!text.is_empty()).then(|| {
        if text.chars().count() > MAX_DESCRIPTION {
            text.chars().take(MAX_DESCRIPTION - 1).chain(['…']).collect()
        } else {
            text
        }
    })
}

/// Puts the lists of several tools together. Entries that are the same thing on disk (a skill in a shared folder
/// such as `~/.agents/skills`, or links to it from each tool's own folder) become one entry that names every tool
/// in `used_by`. The entry kept is the first one in list order, so Claude Code's, which can be deleted, wins.
pub fn merge(lists: Vec<(&'static str, Vec<Extension>)>) -> Vec<Extension> {
    let mut merged: Vec<Extension> = Vec::new();
    let mut index: std::collections::HashMap<PathBuf, usize> = std::collections::HashMap::new();
    for (agent, items) in lists {
        for item in items {
            let real = fs::canonicalize(&item.path).unwrap_or_else(|_| PathBuf::from(&item.path));
            match index.get(&real) {
                Some(&at) => {
                    if !merged[at].used_by.iter().any(|user| user == agent) {
                        merged[at].used_by.push(agent.to_string());
                    }
                }
                None => {
                    index.insert(real, merged.len());
                    merged.push(item);
                }
            }
        }
    }
    merged.sort_by_key(|item| (item.kind as u8, item.name.to_lowercase()));
    merged
}

fn markdown_files(dir: &Path, depth: usize) -> Vec<PathBuf> {
    let Ok(entries) = fs::read_dir(dir) else { return Vec::new() };
    let mut files = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if entry.file_name().to_string_lossy().starts_with('.') {
            continue;
        }
        if path.is_dir() {
            if depth > 1 && !entry.file_type().is_ok_and(|kind| kind.is_symlink()) {
                files.extend(markdown_files(&path, depth - 1));
            }
        } else if path.extension().is_some_and(|ext| ext == "md") {
            files.push(path);
        }
    }
    files
}

#[derive(Deserialize)]
struct Installed {
    plugins: std::collections::HashMap<String, Vec<Install>>,
}

#[derive(Deserialize)]
struct Install {
    #[serde(rename = "installPath")]
    install_path: Option<PathBuf>,
}

fn plugins(config_dir: &Path) -> Vec<(String, PathBuf)> {
    let Ok(bytes) = fs::read(config_dir.join("plugins").join("installed_plugins.json")) else {
        return Vec::new();
    };
    let Ok(installed) = serde_json::from_slice::<Installed>(&bytes) else {
        return Vec::new();
    };
    let mut found: Vec<(String, PathBuf)> = installed
        .plugins
        .into_iter()
        .filter_map(|(name, installs)| Some((name, installs.into_iter().rev().find_map(|install| install.install_path)?)))
        .filter(|(_, path)| path.is_dir())
        .collect();
    found.sort();
    found
}

#[derive(Default, Debug, PartialEq)]
pub(crate) struct Meta {
    pub name: Option<String>,
    pub description: Option<String>,
}

pub(crate) fn frontmatter(text: &str) -> Meta {
    let mut lines = text.trim_start_matches('\u{feff}').lines();
    if lines.next().map(str::trim) != Some("---") {
        return Meta::default();
    }
    let body: Vec<&str> = lines.take_while(|line| line.trim() != "---").collect();
    let value = |key: &str| -> Option<String> {
        let index = body
            .iter()
            .position(|line| line.strip_prefix(key).is_some_and(|rest| rest.starts_with(':')))?;
        let inline = body[index][key.len() + 1..].trim();
        let text = if matches!(inline, "|" | ">" | "|-" | ">-" | "") {
            body[index + 1..]
                .iter()
                .take_while(|line| line.starts_with([' ', '\t']) || line.trim().is_empty())
                .map(|line| line.trim())
                .collect::<Vec<_>>()
                .join(" ")
        } else {
            inline.trim_matches(|c| c == '"' || c == '\'').to_string()
        };
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        (!text.is_empty()).then(|| {
            if text.chars().count() > MAX_DESCRIPTION {
                text.chars().take(MAX_DESCRIPTION - 1).chain(['…']).collect()
            } else {
                text
            }
        })
    };
    Meta {
        name: value("name"),
        description: value("description"),
    }
}

/// Moves a skill or agent into `<root>/agent-dash-trash/<millis>/…`. A symlinked skill moves as a link; its target stays.
pub fn remove(config_dir: &Path, project_dirs: &[PathBuf], id: &str) -> Result<TrashItem, String> {
    let item = list(config_dir, project_dirs)
        .into_iter()
        .find(|item| item.id == id)
        .ok_or("this skill or agent is no longer installed")?;
    if !item.removable {
        return Err("plugin items are managed by the plugin; uninstall the plugin instead".into());
    }
    let root = roots(config_dir, project_dirs)
        .into_iter()
        .find(|root| Path::new(&item.path).starts_with(&root.base))
        .ok_or("unknown location")?;
    let relative = Path::new(&item.path)
        .strip_prefix(&root.base)
        .map_err(|error| error.to_string())?
        .to_path_buf();
    if !inside(Path::new(&item.path), &root.base) {
        return Err("this item lives in a linked folder shared with other tools; remove it there".into());
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_millis() as u64);
    let stamp_dir = root.base.join(TRASH).join(stamp.to_string());
    let target = stamp_dir.join(&relative);
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    }
    if let Err(error) = fs::rename(&item.path, &target) {
        remove_empty(&stamp_dir);
        return Err(format!("could not move {}: {error}", item.path));
    }
    Ok(trash_item(&root, TRASH, stamp, &relative, item.kind, item.name))
}

pub fn trash(config_dir: &Path, project_dirs: &[PathBuf]) -> Vec<TrashItem> {
    let mut items = Vec::new();
    for root in roots(config_dir, project_dirs) {
        for trash in TRASH_FOLDERS {
            // The app makes these folders itself, so a link in their place came from elsewhere (a cloned repository may
            // bring one) and is not followed.
            if !real_dir(&root.base.join(trash)) {
                continue;
            }
            let Ok(stamps) = fs::read_dir(root.base.join(trash)) else {
                continue;
            };
            for stamp_dir in stamps.flatten() {
                let Some(stamp) = stamp_dir.file_name().to_str().and_then(|name| name.parse::<u64>().ok()) else {
                    continue;
                };
                for kind in [Kind::Skill, Kind::Agent] {
                    let folder = stamp_dir.path().join(kind.folder());
                    if !real_dir(&stamp_dir.path()) || !real_dir(&folder) {
                        continue;
                    }
                    let entries = match kind {
                        Kind::Skill => fs::read_dir(&folder)
                            .map(|entries| entries.flatten().map(|entry| entry.path()).collect())
                            .unwrap_or_default(),
                        Kind::Agent => markdown_files(&folder, 2),
                    };
                    for path in entries {
                        let Ok(relative) = path.strip_prefix(stamp_dir.path()) else {
                            continue;
                        };
                        let base = if kind == Kind::Skill { path.file_name() } else { path.file_stem() };
                        let name = base.map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
                        items.push(trash_item(&root, trash, stamp, relative, kind, name));
                    }
                }
            }
        }
    }
    items.sort_by_key(|item| (std::cmp::Reverse(item.deleted_at), item.name.clone()));
    items
}

fn trash_item(root: &Root, trash: &str, stamp: u64, relative: &Path, kind: Kind, name: String) -> TrashItem {
    let trashed = root.base.join(trash).join(stamp.to_string()).join(relative);
    let restore_to = root.base.join(relative);
    TrashItem {
        id: trashed.to_string_lossy().into_owned(),
        kind,
        name,
        owner: root.owner.clone(),
        deleted_at: stamp,
        restorable: fs::symlink_metadata(&restore_to).is_err(),
        restore_to: restore_to.to_string_lossy().into_owned(),
    }
}

pub fn restore(config_dir: &Path, project_dirs: &[PathBuf], id: &str) -> Result<(), String> {
    let item = trash(config_dir, project_dirs)
        .into_iter()
        .find(|item| item.id == id)
        .ok_or("this item is no longer in the trash")?;
    if !item.restorable {
        return Err(format!("{} already exists; remove it first", item.restore_to));
    }
    let restore_to = PathBuf::from(&item.restore_to);
    if restore_to.components().any(|part| matches!(part, Component::ParentDir)) {
        return Err("invalid restore path".into());
    }
    // Links are resolved on both ends: only what lies in the trash moves, and only into the folder it came from.
    let root = roots(config_dir, project_dirs)
        .into_iter()
        .find(|root| Path::new(&item.id).starts_with(&root.base))
        .ok_or("unknown location")?;
    let in_trash = TRASH_FOLDERS
        .iter()
        .any(|folder| inside(Path::new(&item.id), &root.base.join(folder)));
    let parent = restore_to.parent().ok_or("invalid restore path")?;
    if !in_trash || !crate::store::inside(parent, &root.base) {
        return Err("this item is behind a link to another folder; move it by hand".into());
    }
    fs::create_dir_all(parent).map_err(|error| error.to_string())?;
    fs::rename(&item.id, &restore_to).map_err(|error| error.to_string())?;
    let stamp_dir = Path::new(&item.id).ancestors().find(|dir| {
        dir.parent()
            .is_some_and(|parent| TRASH_FOLDERS.iter().any(|folder| parent.ends_with(folder)))
    });
    if let Some(stamp_dir) = stamp_dir {
        remove_empty(stamp_dir);
    }
    Ok(())
}

/// A folder that is not a link to one.
fn real_dir(path: &Path) -> bool {
    fs::symlink_metadata(path).is_ok_and(|meta| meta.is_dir())
}

/// True if the folder holding `path` really lies under `base` once links are resolved.
fn inside(path: &Path, base: &Path) -> bool {
    let (Some(parent), Ok(base)) = (path.parent(), fs::canonicalize(base)) else {
        return false;
    };
    fs::canonicalize(parent).is_ok_and(|parent| parent.starts_with(base))
}

fn remove_empty(dir: &Path) {
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries
            .flatten()
            .filter(|entry| entry.path().is_dir() && fs::read_link(entry.path()).is_err())
        {
            remove_empty(&entry.path());
        }
    }
    let _ = fs::remove_dir(dir);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("agent-dash-ext-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn reads_frontmatter() {
        let meta = frontmatter("---\nname: pdf\ndescription: \"Read and fill PDF forms\"\n---\n# body");
        assert_eq!(
            meta,
            Meta {
                name: Some("pdf".into()),
                description: Some("Read and fill PDF forms".into())
            }
        );
        let folded = frontmatter("---\nname: x\ndescription: >\n  first line\n  second line\nother: y\n---\n");
        assert_eq!(folded.description.as_deref(), Some("first line second line"));
        assert_eq!(frontmatter("# no frontmatter"), Meta::default());
        assert_eq!(frontmatter("---\nname_other: a\n---").name, None);
    }

    #[cfg(unix)]
    #[test]
    fn restores_nothing_through_a_link() {
        let config = temp("restore-link");
        let outside = temp("restore-link-outside");
        fs::create_dir_all(outside.join("secret")).unwrap();
        let stamp = config.join(TRASH).join("1");
        fs::create_dir_all(&stamp).unwrap();
        std::os::unix::fs::symlink(&outside, stamp.join("skills")).unwrap();
        assert!(trash(&config, &[]).is_empty(), "a linked trash folder is not listed");

        // A nested link in the agents folder, and a target folder that has become a link.
        fs::create_dir_all(stamp.join("agents")).unwrap();
        fs::write(outside.join("lead.md"), "x").unwrap();
        std::os::unix::fs::symlink(&outside, stamp.join("agents").join("team")).unwrap();
        for item in trash(&config, &[]) {
            assert!(restore(&config, &[], &item.id).is_err(), "{}", item.id);
        }
        fs::remove_file(stamp.join("agents").join("team")).unwrap();
        fs::write(stamp.join("agents").join("own.md"), "x").unwrap();
        std::os::unix::fs::symlink(&outside, config.join("agents")).unwrap();
        let item = trash(&config, &[]).remove(0);
        assert!(restore(&config, &[], &item.id).is_err());
        assert!(outside.join("lead.md").exists() && outside.join("secret").exists() && !outside.join("own.md").exists());
        fs::remove_file(config.join("agents")).unwrap();
        restore(&config, &[], &item.id).unwrap();
        assert!(config.join("agents").join("own.md").exists());
        fs::remove_dir_all(&config).unwrap();
        fs::remove_dir_all(&outside).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn keeps_shared_files_behind_a_linked_folder() {
        let config = temp("linked");
        let shared = temp("linked-shared");
        fs::create_dir_all(shared.join("team")).unwrap();
        fs::write(
            shared.join("team").join("lead.md"),
            "---
name: lead
---
",
        )
        .unwrap();
        fs::write(
            shared.join("solo.md"),
            "---
name: solo
---
",
        )
        .unwrap();
        fs::create_dir_all(config.join("agents")).unwrap();
        std::os::unix::fs::symlink(shared.join("team"), config.join("agents").join("team")).unwrap();
        std::os::unix::fs::symlink(&shared, config.join("skills-unused")).unwrap();
        let names: Vec<String> = list(&config, &[]).into_iter().map(|item| item.name).collect();
        assert!(!names.contains(&"lead".to_string()), "a linked sub-folder is not walked");
        fs::remove_dir_all(config.join("agents")).unwrap();
        std::os::unix::fs::symlink(&shared, config.join("agents")).unwrap();
        let solo = list(&config, &[]).into_iter().find(|item| item.name == "solo").unwrap();
        assert!(
            remove(&config, &[], &solo.id).is_err(),
            "a file reached through a linked agents/ folder stays put"
        );
        assert!(shared.join("solo.md").is_file());
        fs::remove_dir_all(&config).unwrap();
        fs::remove_dir_all(&shared).unwrap();
    }

    #[test]
    fn lists_removes_and_restores() {
        let config = temp("config");
        let project = temp("project");
        fs::create_dir_all(config.join("skills").join("pdf")).unwrap();
        fs::write(
            config.join("skills").join("pdf").join("SKILL.md"),
            "---\nname: pdf\ndescription: PDF tools\n---\n",
        )
        .unwrap();
        fs::create_dir_all(config.join("skills").join(".trash").join("old")).unwrap();
        fs::create_dir_all(config.join("skills").join("no-skill-file")).unwrap();
        fs::create_dir_all(project.join(".claude").join("agents").join("team")).unwrap();
        fs::write(
            project.join(".claude").join("agents").join("reviewer.md"),
            "---\nname: reviewer\ndescription: Reviews code\n---\n",
        )
        .unwrap();
        fs::write(
            project.join(".claude").join("agents").join("team").join("lead.md"),
            "no frontmatter",
        )
        .unwrap();
        let plugin = config.join("plugins").join("cache").join("demo");
        fs::create_dir_all(plugin.join("skills").join("plug")).unwrap();
        fs::write(plugin.join("skills").join("plug").join("SKILL.md"), "---\nname: plug\n---\n").unwrap();
        fs::write(
            config.join("plugins").join("installed_plugins.json"),
            serde_json::json!({"version": 2, "plugins": {"demo@market": [{"scope": "user", "installPath": plugin}]}}).to_string(),
        )
        .unwrap();

        let projects = vec![project.clone()];
        let items = list(&config, &projects);
        let names: Vec<_> = items.iter().map(|item| (item.name.as_str(), item.scope, item.removable)).collect();
        assert_eq!(
            names,
            vec![
                ("pdf", Scope::User, true),
                ("plug", Scope::Plugin, false),
                ("lead", Scope::Project, true),
                ("reviewer", Scope::Project, true)
            ]
        );
        assert_eq!(items[0].description.as_deref(), Some("PDF tools"));

        let plug = items.iter().find(|item| item.name == "plug").unwrap();
        assert!(remove(&config, &projects, &plug.id).is_err());
        assert!(remove(&config, &projects, "/etc/passwd").is_err());

        let pdf = items.iter().find(|item| item.name == "pdf").unwrap();
        let trashed = remove(&config, &projects, &pdf.id).unwrap();
        assert!(!config.join("skills").join("pdf").exists());
        let lead = items.iter().find(|item| item.name == "lead").unwrap();
        remove(&config, &projects, &lead.id).unwrap();
        assert_eq!(list(&config, &projects).len(), 2);

        let in_trash = trash(&config, &projects);
        assert_eq!(in_trash.len(), 2);
        assert!(in_trash.iter().all(|item| item.restorable));
        restore(&config, &projects, &trashed.id).unwrap();
        assert!(config.join("skills").join("pdf").join("SKILL.md").is_file());
        let lead_trash = trash(&config, &projects).into_iter().find(|item| item.name == "lead").unwrap();
        restore(&config, &projects, &lead_trash.id).unwrap();
        assert!(project.join(".claude").join("agents").join("team").join("lead.md").is_file());
        assert!(trash(&config, &projects).is_empty());
        assert!(fs::read_dir(config.join(TRASH)).unwrap().next().is_none());
        assert!(
            !config.join(LEGACY_TRASH).exists(),
            "nothing new goes to the folder of the old name"
        );

        fs::remove_dir_all(&config).unwrap();
        fs::remove_dir_all(&project).unwrap();
    }

    #[test]
    fn restores_what_the_first_version_deleted() {
        let config = temp("legacy");
        let old = config.join(LEGACY_TRASH).join("1700000000000");
        fs::create_dir_all(old.join("skills").join("pdf")).unwrap();
        fs::write(old.join("skills").join("pdf").join("SKILL.md"), "---\nname: pdf\n---\n").unwrap();
        fs::create_dir_all(old.join("agents")).unwrap();
        fs::write(old.join("agents").join("reviewer.md"), "---\nname: reviewer\n---\n").unwrap();
        fs::create_dir_all(config.join("skills").join("csv")).unwrap();
        fs::write(config.join("skills").join("csv").join("SKILL.md"), "---\nname: csv\n---\n").unwrap();

        let csv = list(&config, &[]).into_iter().find(|item| item.name == "csv").unwrap();
        let deleted = remove(&config, &[], &csv.id).unwrap();
        assert!(
            Path::new(&deleted.id).starts_with(config.join(TRASH)),
            "a new deletion goes to the new folder"
        );

        let items = trash(&config, &[]);
        let names: Vec<_> = items.iter().map(|item| (item.name.as_str(), item.deleted_at)).collect();
        assert_eq!(names.len(), 3);
        assert!(names.contains(&("pdf", 1_700_000_000_000)) && names.contains(&("reviewer", 1_700_000_000_000)));
        assert_eq!(trash_dirs(&config, &[]), vec![config.join(TRASH), config.join(LEGACY_TRASH)]);

        for item in items {
            assert!(item.restorable);
            restore(&config, &[], &item.id).unwrap();
        }
        assert!(config.join("skills").join("pdf").join("SKILL.md").is_file());
        assert!(config.join("agents").join("reviewer.md").is_file());
        assert!(config.join("skills").join("csv").join("SKILL.md").is_file());
        assert!(trash(&config, &[]).is_empty());
        assert!(
            fs::read_dir(config.join(LEGACY_TRASH)).unwrap().next().is_none(),
            "the emptied time folder is removed"
        );

        fs::remove_dir_all(&config).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn moves_only_the_link_of_a_linked_skill() {
        let config = temp("link");
        let shared = temp("shared");
        fs::create_dir_all(shared.join("tool")).unwrap();
        fs::write(shared.join("tool").join("SKILL.md"), "---\nname: tool\n---\n").unwrap();
        fs::create_dir_all(config.join("skills")).unwrap();
        std::os::unix::fs::symlink(shared.join("tool"), config.join("skills").join("tool")).unwrap();
        let item = list(&config, &[]).into_iter().next().unwrap();
        assert!(item.link_target.is_some());
        remove(&config, &[], &item.id).unwrap();
        assert!(shared.join("tool").join("SKILL.md").is_file());
        assert!(fs::symlink_metadata(config.join("skills").join("tool")).is_err());
        fs::remove_dir_all(&config).unwrap();
        fs::remove_dir_all(&shared).unwrap();
    }
}
