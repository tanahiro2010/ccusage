use std::{
    collections::VecDeque,
    fs,
    ops::ControlFlow,
    path::{Path, PathBuf},
    time::SystemTime,
};

use ccusage_core::{Diagnostics, Skip, SkipKind, cli::home::path_identity, fast::FxHashSet};

pub fn collect_files_with_extension(
    dir: &Path,
    extension: &str,
    files: &mut Vec<PathBuf>,
    diagnostics: &Diagnostics,
) {
    collect_files_matching(
        dir,
        &|path| path.extension().is_some_and(|ext| ext == extension),
        files,
        diagnostics,
    );
}

pub fn collect_files_matching(
    dir: &Path,
    matches: &dyn Fn(&Path) -> bool,
    files: &mut Vec<PathBuf>,
    diagnostics: &Diagnostics,
) {
    let _ = visit_files_matching(
        dir,
        matches,
        &mut |path| {
            files.push(path);
            ControlFlow::Continue(())
        },
        diagnostics,
    );
}

/// Visits usage files with the modification time the walk already holds, if any.
pub fn visit_listed_usage_files(
    dir: &Path,
    visit: &mut dyn FnMut(PathBuf, Option<SystemTime>),
    diagnostics: &Diagnostics,
) {
    let _ = walk_files(
        dir,
        &|path| path.extension().is_some_and(|ext| ext == "jsonl"),
        &mut |path, modified| {
            visit(path, modified);
            ControlFlow::Continue(())
        },
        diagnostics,
    );
}

pub fn visit_files_matching(
    dir: &Path,
    matches: &dyn Fn(&Path) -> bool,
    visit: &mut dyn FnMut(PathBuf) -> ControlFlow<()>,
    diagnostics: &Diagnostics,
) -> ControlFlow<()> {
    walk_files(dir, matches, &mut |path, _| visit(path), diagnostics)
}

fn walk_files(
    dir: &Path,
    matches: &dyn Fn(&Path) -> bool,
    visit: &mut dyn FnMut(PathBuf, Option<SystemTime>) -> ControlFlow<()>,
    diagnostics: &Diagnostics,
) -> ControlFlow<()> {
    let mut walk = FileWalk {
        matches,
        visit,
        diagnostics,
        seen: FxHashSet::default(),
        links_after_ordinary_tree: VecDeque::new(),
    };
    walk.visit_directory(dir, path_identity(dir))?;
    while let Some(path) = walk.links_after_ordinary_tree.pop_front() {
        walk.visit_symlink(path)?;
    }
    ControlFlow::Continue(())
}

struct FileWalk<'a> {
    matches: &'a dyn Fn(&Path) -> bool,
    visit: &'a mut dyn FnMut(PathBuf, Option<SystemTime>) -> ControlFlow<()>,
    diagnostics: &'a Diagnostics,
    seen: FxHashSet<PathBuf>,
    links_after_ordinary_tree: VecDeque<PathBuf>,
}

impl FileWalk<'_> {
    fn visit_directory(&mut self, dir: &Path, identity: PathBuf) -> ControlFlow<()> {
        if !self.seen.insert(identity.clone()) {
            return ControlFlow::Continue(());
        }
        for (path, file_type, modified) in listed_entries(dir, self.diagnostics, listed_modified) {
            if file_type.is_symlink() {
                self.links_after_ordinary_tree.push_back(path);
            } else if self.is_candidate(&path, file_type)
                && let Some(name) = path.file_name()
            {
                let identity = identity.join(name);
                self.visit_entry(path, file_type, modified, identity)?;
            }
        }
        ControlFlow::Continue(())
    }

    fn visit_symlink(&mut self, path: PathBuf) -> ControlFlow<()> {
        let Ok(metadata) = fs::metadata(&path) else {
            self.diagnostics.record(Skip::unit(
                &path,
                SkipKind::Unreadable,
                "cannot read file type",
            ));
            return ControlFlow::Continue(());
        };
        let file_type = metadata.file_type();
        if !self.is_candidate(&path, file_type) {
            return ControlFlow::Continue(());
        }

        let identity = path_identity(&path);
        if identity == path {
            self.diagnostics.record(Skip::unit(
                &path,
                SkipKind::Unreadable,
                "cannot resolve symlink",
            ));
            return ControlFlow::Continue(());
        }
        self.visit_entry(path, file_type, metadata.modified().ok(), identity)
    }

    fn is_candidate(&self, path: &Path, file_type: fs::FileType) -> bool {
        file_type.is_dir() || (file_type.is_file() && (self.matches)(path))
    }

    fn visit_entry(
        &mut self,
        path: PathBuf,
        file_type: fs::FileType,
        modified: Option<SystemTime>,
        identity: PathBuf,
    ) -> ControlFlow<()> {
        if file_type.is_dir() {
            self.visit_directory(&path, identity)
        } else if self.seen.insert(identity) {
            (self.visit)(path, modified)
        } else {
            ControlFlow::Continue(())
        }
    }
}

pub fn any_file_matching(
    dir: &Path,
    matches: &dyn Fn(&Path) -> bool,
    diagnostics: &Diagnostics,
) -> bool {
    visit_files_matching(dir, matches, &mut |_| ControlFlow::Break(()), diagnostics).is_break()
}

pub fn dir_entries(dir: &Path, diagnostics: &Diagnostics) -> Vec<(PathBuf, fs::FileType)> {
    listed_entries(dir, diagnostics, |_, _| ())
        .into_iter()
        .map(|(path, file_type, ())| (path, file_type))
        .collect()
}

// NOTE(2026-12-09): Windows fills a directory entry's metadata from the listing itself, so its mtime costs no request, while a Unix entry's metadata is another stat. Only the free one is taken.
fn listed_modified(entry: &fs::DirEntry, file_type: fs::FileType) -> Option<SystemTime> {
    if cfg!(windows) && file_type.is_file() {
        entry.metadata().ok()?.modified().ok()
    } else {
        None
    }
}

fn listed_entries<T>(
    dir: &Path,
    diagnostics: &Diagnostics,
    listed: impl Fn(&fs::DirEntry, fs::FileType) -> T,
) -> Vec<(PathBuf, fs::FileType, T)> {
    let entries = match fs::read_dir(dir) {
        Ok(entries) => entries,
        Err(error) => {
            if error.kind() != std::io::ErrorKind::NotFound {
                diagnostics.record(Skip::unit(
                    dir,
                    SkipKind::Unreadable,
                    "cannot read directory",
                ));
            }
            return Vec::new();
        }
    };
    let mut entries: Vec<_> = entries
        .filter_map(|entry| {
            let Ok(entry) = entry else {
                diagnostics.record(Skip::unit(
                    dir,
                    SkipKind::ReadInterrupted,
                    "cannot read directory entry",
                ));
                return None;
            };
            let path = entry.path();
            match entry.file_type() {
                Ok(file_type) => {
                    let listed = listed(&entry, file_type);
                    Some((path, file_type, listed))
                }
                Err(_) => {
                    diagnostics.record(Skip::unit(
                        &path,
                        SkipKind::Unreadable,
                        "cannot read file type",
                    ));
                    None
                }
            }
        })
        .collect();
    entries.sort_unstable_by(|left, right| left.0.as_os_str().cmp(right.0.as_os_str()));
    entries
}

#[cfg(test)]
mod tests;
