use crate::database::projects::key;
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

#[cfg(windows)]
fn fixed(path: &Path) -> bool {
    use std::path::{Component, Prefix};
    let Some(Component::Prefix(p)) = path.components().next() else {
        return false;
    };
    let (Prefix::Disk(letter) | Prefix::VerbatimDisk(letter)) = p.kind() else {
        return false;
    };
    let root = [letter as u16, 58, 92, 0];
    // DRIVE_FIXED。断开的映射盘、UNC 和移动盘即使返回 NotFound 也保留。
    unsafe {
        windows::Win32::Storage::FileSystem::GetDriveTypeW(windows::core::PCWSTR(root.as_ptr()))
            == 3
    }
}
#[cfg(not(windows))]
fn fixed(path: &Path) -> bool {
    !["/Volumes", "/mnt", "/media", "/run/media"]
        .iter()
        .any(|p| path.starts_with(p))
}

#[derive(Default)]
pub(super) struct Inspection {
    missing: HashSet<String>,
    pub unavailable: HashSet<String>,
}
impl Inspection {
    pub fn inspect(paths: &[PathBuf]) -> Self {
        let mut result = Self::default();
        for path in paths {
            result.check(path, fixed(path));
        }
        result
    }
    fn check(&mut self, path: &Path, local: bool) {
        match path.metadata() {
            Ok(m) if m.is_dir() => (),
            Ok(_) if local => {
                self.missing.insert(key(path));
            }
            Err(e)
                if local
                    && e.kind() == std::io::ErrorKind::NotFound
                    && path.parent().is_some_and(Path::is_dir)
                    && !path.is_symlink() =>
            {
                self.missing.insert(key(path));
            }
            _ => {
                self.unavailable.insert(key(path));
            }
        }
    }
    pub fn filter(&self, paths: &mut Vec<PathBuf>) {
        paths.retain(|p| !self.missing.contains(&key(p)));
    }
}

#[test]
fn only_confirmed_local_deletions_are_filtered() {
    let dir = tempfile::tempdir().expect("temporary directory");
    let deleted = dir.path().join("deleted");
    let offline = dir.path().join("offline");
    let unknown = deleted.join("unreachable");
    let mut paths = vec![
        deleted.clone(),
        offline.clone(),
        unknown.clone(),
        dir.path().to_owned(),
    ];
    let mut result = Inspection::default();
    for p in &paths {
        result.check(p, p != &offline);
    }
    result.filter(&mut paths);
    assert_eq!(
        paths,
        [offline.clone(), unknown.clone(), dir.path().to_owned()]
    );
    assert_eq!(
        result.unavailable,
        HashSet::from([key(&offline), key(&unknown)])
    );
    std::fs::create_dir(&deleted).expect("restore");
    assert!(Inspection::inspect(&[deleted]).unavailable.is_empty());
}
