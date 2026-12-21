/// The directory that holds a script, which the IDE uses as its base.
///
/// Mirrors Rust `Path::parent()` on Windows for the paths the IDE sees, so a
/// script opened from a dialog gets the same base as one passed on the command
/// line (`startup_script`). A root keeps its trailing separator: `C:\x.rhai`
/// gives `C:\`, not the drive-relative `C:`.
export function scriptDir(path) {
  const root = rootLength(path);
  const lastSep = Math.max(path.lastIndexOf("\\"), path.lastIndexOf("/"));
  if (lastSep < root) {
    // The only separator (if any) belongs to the root, e.g. `C:\x.rhai`,
    // `\\server\share\x.rhai`, `/x.rhai`, or no separator at all.
    return root > 0 ? path.slice(0, root) : ".";
  }
  return path.slice(0, lastSep);
}

/// Length of the root prefix: `\\server\share\`, `C:\`, `C:`, `\` or none.
function rootLength(path) {
  const unc = /^[\\/]{2}[^\\/]+[\\/][^\\/]+[\\/]?/.exec(path);
  if (unc) return unc[0].length;
  const drive = /^[A-Za-z]:[\\/]?/.exec(path);
  if (drive) return drive[0].length;
  if (/^[\\/]/.test(path)) return 1;
  return 0;
}
