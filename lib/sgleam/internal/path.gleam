/// The path that the user gave for `file`. The path of a module starts at the
/// root of the package, and the user gave the path from `src`.
pub fn to_user(file: String) -> String {
  case file {
    "src/" <> file -> file
    file -> file
  }
}
