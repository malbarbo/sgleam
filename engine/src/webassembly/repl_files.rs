//! Where a line of a module that the REPL wrote is, for the user. This is
//! `repl_location` of `sgleam_ffi.mjs`.

use std::collections::HashMap;

use crate::engine::ReplFile;
use crate::repl::REPL_PATH;

/// Where a line of a module is, for the user.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Place {
    /// In a file of the user.
    File,
    /// In an input of the REPL, with the text that says where.
    Input(String),
    /// In a line that the REPL wrote, or in one that is not known, with the
    /// name of the REPL.
    Written(&'static str),
}

/// The modules that the REPL wrote in a session, with the line of the input
/// behind each of their lines. A program alone has none.
#[derive(Default)]
pub(super) struct ReplFiles(HashMap<String, Vec<u32>>);

impl Extend<ReplFile> for ReplFiles {
    fn extend<I: IntoIterator<Item = ReplFile>>(&mut self, files: I) {
        self.0
            .extend(files.into_iter().map(|file| (file.path, file.lines)));
    }
}

impl ReplFiles {
    /// Where the line `line` of the module `file` is.
    pub(super) fn place(&self, file: &str, line: Option<usize>) -> Place {
        let Some(lines) = self.0.get(file) else {
            return Place::File;
        };
        match line.and_then(|line| lines.get(line)) {
            None | Some(0) => Place::Written(REPL_PATH),
            Some(line) => Place::Input(format!("{REPL_PATH}:{line}")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Place, ReplFile, ReplFiles};

    #[test]
    fn a_line_goes_back_to_the_input() {
        let mut files = ReplFiles::default();
        files.extend([ReplFile {
            path: "src/repl1.gleam".into(),
            lines: vec![0, 0, 3],
        }]);
        let place = |file, line| files.place(file, line);
        assert_eq!(
            place("src/repl1.gleam", Some(2)),
            Place::Input("<repl>:3".into())
        );
        for line in [Some(1), Some(3), None] {
            assert_eq!(place("src/repl1.gleam", line), Place::Written("<repl>"));
        }
        assert_eq!(place("src/m.gleam", Some(2)), Place::File);
    }
}
