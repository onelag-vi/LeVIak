use std::fs::File;
use std::io::{self, Seek};
use std::os::fd::{AsFd, OwnedFd};
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use leviak_core::paths;
use rustix::fs::{self as at, AtFlags, Dir, FileType, Mode, OFlags};
use rustix::io::Errno;

use super::{Args, EXE, Installed, channel_of, current, mods_folders, short, shortcut, versions};
use crate::revision;
use crate::run::failure::{At, Failure};

fn in_use() -> impl Iterator<Item = PathBuf> {
    std::fs::read_dir("/proc")
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|process| std::fs::read_link(process.path().join("exe")).ok())
        .filter_map(|exe| exe.parent().map(Path::to_path_buf))
}

struct Folder(OwnedFd);

impl Folder {
    fn open(parent: impl AsFd, path: impl rustix::path::Arg) -> io::Result<Self> {
        let flags = OFlags::DIRECTORY | OFlags::NOFOLLOW | OFlags::CLOEXEC;
        Ok(Self(at::openat(parent, path, flags, Mode::empty())?))
    }

    fn ensure(parent: impl AsFd, path: &Path) -> io::Result<Self> {
        match at::mkdirat(&parent, path, Mode::from_raw_mode(0o777)) {
            Ok(()) | Err(Errno::EXIST) => Self::open(parent, path),
            Err(err) => Err(err.into()),
        }
    }

    fn contains(&self, name: &str, kind: FileType) -> io::Result<bool> {
        match at::statat(&self.0, name, AtFlags::SYMLINK_NOFOLLOW) {
            Ok(stat) if FileType::from_raw_mode(stat.st_mode) == kind => Ok(true),
            Ok(_) => Err(Errno::INVAL.into()),
            Err(Errno::NOENT) => Ok(false),
            Err(err) => Err(err.into()),
        }
    }

    fn copy_exe(&self, mut input: File, partial: &str) -> io::Result<()> {
        input.rewind()?;
        let mode = input.metadata()?.permissions().mode() & 0o777;
        let flags = OFlags::WRONLY | OFlags::CREATE | OFlags::EXCL | OFlags::CLOEXEC | OFlags::NOFOLLOW;
        let mut output = File::from(at::openat(&self.0, partial, flags, Mode::from_raw_mode(mode))?);
        io::copy(&mut input, &mut output)
            .and_then(|_| output.set_permissions(std::fs::Permissions::from_mode(mode)))
            .and_then(|_| {
                drop(output);
                at::renameat(&self.0, partial, &self.0, EXE).map_err(Into::into)
            })
            .inspect_err(|_| {
                let _ = at::unlinkat(&self.0, partial, AtFlags::empty());
            })
    }

    fn prune(&self, active: &Self, keep: impl IntoIterator<Item = PathBuf>) {
        let Ok(active) = at::fstat(&active.0) else { return };
        let mut kept = vec![active];
        kept.extend(keep.into_iter().filter_map(|path| at::stat(path).ok()));
        self.clear(Some(&kept));
    }

    fn clear(&self, versions: Option<&[at::Stat]>) {
        let Ok(entries) = Dir::read_from(&self.0) else { return };
        for entry in entries.flatten() {
            let name = entry.file_name();
            if matches!(name.to_bytes(), b"." | b"..") {
                continue;
            }
            let Ok(stat) = at::statat(&self.0, name, AtFlags::SYMLINK_NOFOLLOW) else { continue };
            let keep = |target: at::Stat| versions.is_some_and(|files| {
                files.iter().any(|s| (s.st_dev, s.st_ino) == (target.st_dev, target.st_ino))
            });
            let flags = match FileType::from_raw_mode(stat.st_mode) {
                FileType::Directory => {
                    let Ok(child) = Self::open(&self.0, name) else { continue };
                    if versions.is_some() && at::fstat(&child.0).map_or(true, keep) {
                        continue;
                    }
                    child.clear(None);
                    AtFlags::REMOVEDIR
                }
                FileType::Symlink if versions.is_some() => {
                    if at::statat(&self.0, name, AtFlags::empty()).is_ok_and(keep) {
                        continue;
                    }
                    AtFlags::empty()
                }
                _ if versions.is_some() => continue,
                _ => AtFlags::empty(),
            };
            let _ = at::unlinkat(&self.0, name, flags);
        }
    }
}

fn unique_temp_suffix() -> String {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("{}.{seq}", std::process::id())
}

pub fn install(args: &Args) -> Result<Installed, Failure> {
    let exe = std::env::current_exe().at("this program's own file")?;
    let mut input = File::open(&exe).at(exe.display())?;
    let mut hasher = blake3::Hasher::new();
    hasher.update_reader(&mut input).at(exe.display())?;
    let name = format!("{}-{}", short(revision::COMMIT), &hasher.finalize().to_hex()[..8]);
    let versions_dir = versions();
    std::fs::create_dir_all(paths::data_home()).at(versions_dir.display())?;
    let builds = Folder::ensure(at::CWD, &versions_dir).at(versions_dir.display())?;
    let folder = versions_dir.join(&name);
    let to = folder.join(EXE);
    let build = Folder::ensure(&builds.0, Path::new(&name)).at(folder.display())?;
    if !build.contains(EXE, FileType::RegularFile).at(to.display())? {
        build.copy_exe(input, &format!(".partial.{}", unique_temp_suffix())).at(to.display())?;
    }
    let mut checkout = args.checkout();
    if let Some((source, _)) = &mut checkout && args.staged {
        let staging = paths::data_home().join("staging/source");
        let stored = folder.join("source");
        if source.canonicalize().at(source.display())? != staging.canonicalize().at(staging.display())? {
            return Err(Failure::Source("The update folder changed.".into()));
        }
        let exists = build.contains("source", FileType::Directory).at(stored.display())?;
        crate::mod_builds::Source::verified(if exists { stored.clone() } else { staging.clone() })
            .map_err(|why| Failure::Source(why.to_string()))?;
        if !exists {
            at::renameat(at::CWD, &staging, &build.0, "source")
                .map_err(io::Error::from)
                .at(stored.display())?;
        }
        *source = stored;
    }
    let previous = std::fs::canonicalize(current()).ok();
    shortcut(&current().join(EXE))?;
    activate(&folder)?;
    // The Mods page lists the default mods folder once the install made it, with the mods it offers to build.
    let _ = std::fs::create_dir_all(paths::mods());
    // The mods are extra: whatever happens to them, the install stands.
    if let Some((source, adopt)) = checkout {
        crate::mod_builds::install(&crate::mod_builds::Source::installer(source), &mods_folders(), adopt.as_deref());
    }
    builds.prune(&build, in_use().chain(previous));
    let commit = short(revision::COMMIT).to_owned();
    Ok(Installed {
        channel: channel_of(&folder, &commit),
        commit,
        exe: to,
    })
}

pub fn activate(folder: &Path) -> Result<(), Failure> {
    let link = current();
    let next = link.with_file_name(format!(".current.{}", unique_temp_suffix()));
    let version = folder.file_name().ok_or_else(|| Failure::Source("Missing build ID".into()))?;
    std::os::unix::fs::symlink(Path::new("versions").join(version), &next).at(next.display())?;
    std::fs::rename(&next, &link).inspect_err(|_| {
        let _ = std::fs::remove_file(&next);
    }).at(link.display())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prune_unlinks_symlinks_without_deleting_targets_and_keeps_active_versions() {
        let root = tempfile::tempdir().expect("tempdir");
        let versions_dir = root.path().join("versions");
        let outside_dir = root.path().join("outside");
        std::fs::create_dir_all(&versions_dir).unwrap();
        std::fs::create_dir_all(&outside_dir).unwrap();
        let precious = outside_dir.join("precious.txt");
        std::fs::write(&precious, b"do not delete").unwrap();

        let keep_dir = versions_dir.join("keep-build");
        let running_dir = versions_dir.join("running-build");
        let old_dir = versions_dir.join("old-build");
        std::fs::create_dir_all(&keep_dir).unwrap();
        std::fs::create_dir_all(&running_dir).unwrap();
        std::fs::create_dir_all(&old_dir).unwrap();
        std::fs::write(old_dir.join("leviak"), b"old").unwrap();

        let link_outside = versions_dir.join("link-outside");
        let link_keep = versions_dir.join("link-keep");
        let broken_link = versions_dir.join("broken-link");
        let stray_file = versions_dir.join("notes.txt");
        let nested_link = old_dir.join("nested-link");
        std::os::unix::fs::symlink(&outside_dir, &link_outside).unwrap();
        std::os::unix::fs::symlink(&keep_dir, &link_keep).unwrap();
        std::os::unix::fs::symlink(root.path().join("missing"), &broken_link).unwrap();
        std::os::unix::fs::symlink(&outside_dir, &nested_link).unwrap();
        std::fs::write(&stray_file, b"keep unrelated regular file").unwrap();

        let active = Folder::open(at::CWD, &keep_dir).unwrap();
        Folder::open(at::CWD, &versions_dir).unwrap().prune(&active, [running_dir.clone()]);

        assert!(precious.is_file(), "symlink target contents must never be deleted");
        assert_eq!(std::fs::read(&precious).unwrap(), b"do not delete");
        assert!(link_outside.symlink_metadata().is_err(), "stale symlink itself should be unlinked");
        assert!(broken_link.symlink_metadata().is_err(), "dangling symlink should be unlinked");
        assert!(!old_dir.exists(), "stale version directory should be removed");
        assert!(stray_file.is_file(), "unrelated regular files in versions/ must be skipped");
        assert_eq!(std::fs::read(&stray_file).unwrap(), b"keep unrelated regular file");
        assert!(keep_dir.is_dir(), "kept version directory must remain");
        assert!(running_dir.is_dir(), "running version directory must remain");
        assert!(link_keep.symlink_metadata().is_ok(), "symlink pointing to kept version must remain");
    }

    #[test]
    fn prune_rejects_symlinked_versions_root_and_copy_rejects_symlink_dest() {
        let root = tempfile::tempdir().expect("tempdir");
        let external = root.path().join("external");
        let external_sub = external.join("subdir");
        std::fs::create_dir_all(&external_sub).unwrap();
        let external_file = external.join("important.txt");
        let external_nested = external_sub.join("nested.txt");
        std::fs::write(&external_file, b"untouched").unwrap();
        std::fs::write(&external_nested, b"also untouched").unwrap();

        let versions_link = root.path().join("versions");
        std::os::unix::fs::symlink(&external, &versions_link).unwrap();
        assert!(Folder::ensure(at::CWD, &versions_link).is_err());

        assert!(external_file.is_file(), "symlinked versions/ must not delete external files");
        assert!(external_nested.is_file(), "symlinked versions/ must not delete external subdirectories");
        assert!(versions_link.symlink_metadata().is_ok());

        let folder = Folder::open(at::CWD, root.path()).unwrap();
        let src = root.path().join("src_bin");
        std::fs::write(&src, b"elf-payload").unwrap();
        std::fs::set_permissions(&src, std::fs::Permissions::from_mode(0o755)).unwrap();

        let target = root.path().join("victim.txt");
        std::fs::write(&target, b"original").unwrap();
        let partial_link = root.path().join(".partial.symlink");
        std::os::unix::fs::symlink(&target, &partial_link).unwrap();
        assert!(folder.copy_exe(File::open(&src).unwrap(), ".partial.symlink").is_err(), "must not follow pre-existing symlink");
        assert_eq!(std::fs::read(&target).unwrap(), b"original");

        folder.copy_exe(File::open(&src).unwrap(), ".partial.fresh").unwrap();
        let fresh = root.path().join(EXE);
        assert_eq!(std::fs::read(&fresh).unwrap(), b"elf-payload");
        assert_eq!(std::fs::metadata(&fresh).unwrap().permissions().mode() & 0o777, 0o755);
    }
}
