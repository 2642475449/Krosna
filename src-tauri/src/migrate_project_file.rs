/// Copy a legacy project configuration only after checking containment.
/// Keep the original for rollback and never overwrite a newer Krosna file.
pub(crate) fn migrate_project_file(root: &Path, file_name: &str) -> Result<(), String> {
    let directory = root.join(".krosna");
    let destination = directory.join(file_name);
    if fs::symlink_metadata(&destination).is_ok() { return Ok(()); }
    let legacy = root.join(LEGACY_PROJECT_DIRECTORY).join(file_name);
    let source = match fs::canonicalize(&legacy) {
        Ok(source) => source,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(error) => return Err(error.to_string()),
    };
    if !source.starts_with(root) || !source.is_file() {
        return Err("旧版项目配置必须位于项目目录内".into());
    }
    if fs::symlink_metadata(&directory).is_ok() {
        let resolved = fs::canonicalize(&directory).map_err(|error| error.to_string())?;
        if !resolved.starts_with(root) { return Err(".krosna 配置路径必须位于项目目录内".into()); }
    }
    fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    let mut temporary = tempfile::NamedTempFile::new_in(&directory).map_err(|error| error.to_string())?;
    let mut input = fs::File::open(source).map_err(|error| error.to_string())?;
    std::io::copy(&mut input, &mut temporary).map_err(|error| error.to_string())?;
    temporary.persist_noclobber(destination).map_err(|error| error.error.to_string())?;
    Ok(())
}
