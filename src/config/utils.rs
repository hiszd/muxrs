use std::io::Write;

const SCHEMA_URL: &str = "https://raw.githubusercontent.com/hiszd/muxrs/main/muxrs-schema.json";

/// Appends a file name or path segment to an existing path, handling slashes correctly.
///
/// # Arguments
/// * `path` - The base path
/// * `addition` - The path segment or file name to append
///
/// # Examples
/// ```
/// assert_eq!(append_path("/home/user", "muxrs.json"), "/home/user/muxrs.json");
/// assert_eq!(append_path("/home/user/", "muxrs.json"), "/home/user/muxrs.json");
/// assert_eq!(append_path("/home/user", "/muxrs.json"), "/home/user/muxrs.json");
/// ```
pub fn append_path(path: &str, addition: &str) -> String {
  match (path.ends_with("/"), addition.starts_with("/")) {
    // if (true, true) then one of the slashes need to be removed.
    // if either is true then just append
    // if both are false then a slash will need to be added in-between
    (true, true) => path[0..path.len() - 1].to_string() + addition,
    (true, false) | (false, true) => path.to_string() + addition,
    (false, false) => path.to_string() + "/" + addition,
  }
}

/// Finds the git repository root directory for the given path.
///
/// # Arguments
/// * `path` - Path to search for git repository (searches upwards)
///
/// # Returns
/// The work directory path of the discovered git repository.
pub fn git_path(path: &str) -> Result<String, git2::Error> {
  match git2::Repository::discover(path) {
    Ok(r) => Ok(r.workdir().unwrap().to_string_lossy().to_string()),
    Err(e) => Err(e),
  }
}

/// Resolves a path by expanding `~` to `$HOME` and converting relative paths to absolute.
///
/// # Arguments
/// * `path` - Path to resolve (may contain `~`, be relative, or absolute)
///
/// # Returns
/// An absolute path with `~` expanded.
pub fn resolve_path(path: &str) -> String {
  let expanded = if let Some(rest) = path.strip_prefix("~") {
    let home = std::env::var("HOME").unwrap_or_default();
    format!("{}{}", home, rest)
  } else {
    path.to_string()
  };
  let path_buf = std::path::PathBuf::from(&expanded);
  std::path::absolute(&path_buf)
    .unwrap_or(path_buf)
    .to_string_lossy()
    .to_string()
}

/// Checks if a file exists at the given path.
///
/// # Arguments
/// * `path` - Path to check
///
/// # Returns
/// true if the file exists, false otherwise.
pub fn exists_file(path: &str) -> bool {
  matches!(std::fs::exists(path), Ok(true))
}

/// Reads the entire contents of a file as a String.
///
/// # Arguments
/// * `path` - Path to the file to read
///
/// # Returns
/// The file contents as a String, or an io::Error.
pub fn read_file(path: &str) -> Result<String, std::io::Error> {
  std::fs::read_to_string(path)
}

/// Injects the `$schema` field into a config JSON value.
///
/// # Arguments
/// * `json` - A serde_json::Value representing a config (must be an object)
///
/// # Returns
/// The same value with `$schema` added, or the original if not an object.
pub fn inject_schema(mut json: serde_json::Value) -> serde_json::Value {
  if let Some(obj) = json.as_object_mut() {
    obj.insert("$schema".to_string(), serde_json::Value::String(SCHEMA_URL.to_string()));
  }
  json
}

/// Writes a string to a file, creating parent directories if needed.
///
/// # Arguments
/// * `path` - Path where the file should be written
/// * `contents` - Contents to write to the file
///
/// # Returns
/// Ok(()) on success, or an io::Error.
pub fn write_file(path: &str, contents: String) -> Result<(), std::io::Error> {
  std::fs::create_dir_all(std::path::Path::new(path).parent().unwrap()).unwrap();
  let file = std::fs::File::create(path);
  match file {
    Ok(mut f) => f.write_all(contents.as_bytes()),
    Err(e) => Err(e),
  }
}

// End of file

// End of file
