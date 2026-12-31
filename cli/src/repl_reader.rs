use std::cell::RefCell;
use std::path::PathBuf;
use std::rc::Rc;

use engine::{
    engine::Engine,
    shell::{Completion, Enter, Shell},
};
use rustyline::{
    Cmd, ConditionalEventHandler, Context, Editor, Event, EventContext, EventHandler, Helper,
    Hinter, KeyCode, KeyEvent, Modifiers, Movement, Prompt, RepeatCount, Result, Validator,
    completion::Completer,
    error::ReadlineError,
    highlight::{CmdKind, Highlighter},
    history::FileHistory,
    validate::{ValidationContext, ValidationResult, Validator},
};

const HISTORY_FILE: &str = "history";

/// What the shell answers for a key.
pub trait Keys {
    fn enter(&mut self, input: &str, cursor: usize) -> Enter;
    fn complete(&mut self, input: &str, cursor: usize) -> Completion;
}

impl<E: Engine> Keys for Shell<E> {
    fn enter(&mut self, input: &str, cursor: usize) -> Enter {
        Shell::enter(self, input, cursor)
    }

    fn complete(&mut self, input: &str, cursor: usize) -> Completion {
        Shell::complete(self, input, cursor)
    }
}

thread_local! {
    /// The shell of the reader. The handler of a key has to be `Send`, which
    /// the shell is not, so it finds the shell here, in the thread that reads.
    static KEYS: RefCell<Option<Rc<RefCell<dyn Keys>>>> = const { RefCell::new(None) };
}

/// Asks the shell of the reader.
fn ask<T>(question: impl FnOnce(&mut dyn Keys) -> T) -> T {
    KEYS.with_borrow(|keys| {
        let keys = keys.as_ref().expect("a reader has a shell");
        question(&mut *keys.borrow_mut())
    })
}

pub struct ReplReader {
    // `next` takes the editor to read and gives it back, except on the read
    // that ends the session, which is how the iteration stops.
    editor: Option<Editor<InputHelper, FileHistory>>,
}

impl ReplReader {
    /// A reader whose keys do what `keys` answers, which nothing may borrow
    /// while the reader reads. A thread has one reader at a time.
    pub fn new(keys: Rc<RefCell<dyn Keys>>, theme: Theme) -> Result<ReplReader> {
        let config = rustyline::Config::builder()
            .completion_type(rustyline::CompletionType::List)
            .build();
        let mut editor = Editor::with_config(config)?;

        let color = engine::error::color_stdout();

        editor.set_helper(Some(InputHelper {
            validator: CompleteInputValidator::default(),
            color,
            theme,
        }));

        editor.bind_sequence(
            KeyEvent(KeyCode::Enter, Modifiers::NONE),
            EventHandler::Conditional(Box::new(AutoIndentHandler)),
        );
        editor.bind_sequence(
            KeyEvent(KeyCode::Tab, Modifiers::NONE),
            EventHandler::Conditional(Box::new(TabHandler)),
        );
        editor.bind_sequence(
            KeyEvent(KeyCode::Backspace, Modifiers::NONE),
            EventHandler::Conditional(Box::new(SmartBackspace)),
        );
        for close in [']', ')', '}'] {
            editor.bind_sequence(
                KeyEvent(KeyCode::Char(close), Modifiers::NONE),
                EventHandler::Conditional(Box::new(AutoDedent(close))),
            );
        }

        if let Some(history) = &history_path() {
            match editor.load_history(history) {
                Ok(()) => {}
                Err(ReadlineError::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => eprintln!("Could not read the history {}: {e}", history.display()),
            }
        }

        KEYS.set(Some(keys));
        Ok(ReplReader {
            editor: Some(editor),
        })
    }

    pub fn set_theme(&mut self, theme: Theme) {
        if let Some(helper) = self.editor.as_mut().and_then(Editor::helper_mut) {
            helper.theme = theme;
        }
    }
}

struct ReplPrompt {
    /// The prompt in the theme's colors, or none when the output takes no color.
    styled: Option<String>,
}

impl Prompt for ReplPrompt {
    fn raw(&self) -> &str {
        "> "
    }

    fn styled(&self) -> &str {
        self.styled.as_deref().unwrap_or(self.raw())
    }

    fn continuation_raw(&self) -> &str {
        "  "
    }
}

impl Iterator for ReplReader {
    type Item = String;

    fn next(&mut self) -> Option<Self::Item> {
        let mut editor = self.editor.take()?;
        let styled = editor
            .helper()
            .filter(|h| h.color)
            .map(|h| format!("{}>{RESET} ", h.theme.palette().prompt));
        let prompt = ReplPrompt { styled };

        match editor.readline(&prompt) {
            Ok(input) => {
                if !input.trim().is_empty() {
                    let _ = editor.add_history_entry(&input);
                }
                self.editor = Some(editor);
                Some(input)
            }
            Err(ReadlineError::Interrupted) => {
                // Ctrl-C throws the input away, so nothing stays pending.
                take_pending(&editor);
                self.editor = Some(editor);
                Some("".into())
            }
            Err(err) => {
                if !matches!(err, ReadlineError::Eof) {
                    eprintln!("Error: {err}");
                }
                save_history(&mut editor);
                // An input that the file cut off still runs, as the user
                // wants to read what is wrong with it.
                let pending = take_pending(&editor);
                (!pending.trim().is_empty()).then_some(pending)
            }
        }
    }
}

// The session can also end without a failed read, as `:quit` does, which drops
// the reader with its editor.
impl Drop for ReplReader {
    fn drop(&mut self) {
        if let Some(editor) = self.editor.as_mut() {
            save_history(editor);
        }
        KEYS.set(None);
    }
}

fn save_history(editor: &mut Editor<InputHelper, FileHistory>) {
    if let Some(history) = &history_path()
        && let Err(e) = editor.save_history(history)
    {
        eprintln!("Could not save the history {}: {e}", history.display());
    }
}

fn take_pending(editor: &Editor<InputHelper, FileHistory>) -> String {
    editor
        .helper()
        .map_or_else(String::new, |helper| helper.validator.pending.take())
}

fn history_path() -> Option<PathBuf> {
    dirs::data_dir().map(|mut p| {
        p.push(crate::NAME);
        if let Err(e) = std::fs::create_dir_all(&p) {
            eprintln!("Could not create {}: {e}", p.display());
        }
        p.push(HISTORY_FILE);
        p
    })
}

#[derive(Helper, Hinter, Validator)]
struct InputHelper {
    #[rustyline(Validator)]
    validator: CompleteInputValidator,
    color: bool,
    theme: Theme,
}

impl Completer for InputHelper {
    type Candidate = String;

    fn complete(&self, line: &str, pos: usize, _ctx: &Context<'_>) -> Result<(usize, Vec<String>)> {
        Ok(match ask(|keys| keys.complete(line, pos)) {
            Completion::Candidates { start, names } => (start, names),
            // `TabHandler` writes the spaces of an indentation.
            Completion::Nothing | Completion::Indent(_) => (pos, vec![]),
        })
    }
}

const RESET: &str = "\x1b[0m";

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Theme {
    Dark,
    Light,
}

impl Theme {
    pub fn parse(name: &str) -> Option<Theme> {
        match name {
            "dark" => Some(Theme::Dark),
            "light" => Some(Theme::Light),
            _ => None,
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Theme::Dark => "dark",
            Theme::Light => "light",
        }
    }

    fn palette(self) -> &'static Palette {
        match self {
            Theme::Dark => &ONE_DARK,
            Theme::Light => &ONE_LIGHT,
        }
    }
}

struct Palette {
    comment: &'static str,
    string: &'static str,
    number: &'static str,
    keyword: &'static str,
    function: &'static str,
    type_: &'static str,
    operator: &'static str,
    command: &'static str,
    prompt: &'static str,
}

// Zed One Dark
const ONE_DARK: Palette = Palette {
    comment: "\x1b[38;2;93;99;111m",
    string: "\x1b[38;2;161;193;129m",
    number: "\x1b[38;2;191;149;106m",
    keyword: "\x1b[38;2;180;119;207m",
    function: "\x1b[38;2;115;173;233m",
    type_: "\x1b[38;2;110;180;191m",
    operator: "\x1b[38;2;110;180;191m",
    command: "\x1b[38;2;130;137;151m",
    prompt: "\x1b[38;2;115;173;233m",
};

// Zed One Light
const ONE_LIGHT: Palette = Palette {
    comment: "\x1b[38;2;162;163;167m",
    string: "\x1b[38;2;100;159;87m",
    number: "\x1b[38;2;173;110;37m",
    keyword: "\x1b[38;2;164;73;171m",
    function: "\x1b[38;2;91;121;227m",
    type_: "\x1b[38;2;56;130;183m",
    operator: "\x1b[38;2;56;130;183m",
    command: "\x1b[38;2;105;108;119m",
    prompt: "\x1b[38;2;91;121;227m",
};

const KEYWORDS: &[&str] = &[
    "as", "assert", "case", "const", "echo", "else", "external", "fn", "if", "import", "let",
    "opaque", "panic", "pub", "todo", "type", "use",
];

impl Highlighter for InputHelper {
    fn highlight<'l>(&self, line: &'l str, _pos: usize) -> std::borrow::Cow<'l, str> {
        if self.color {
            std::borrow::Cow::Owned(highlight_gleam(line, self.theme.palette()))
        } else {
            std::borrow::Cow::Borrowed(line)
        }
    }

    fn highlight_char(&self, _line: &str, _pos: usize, _forced: CmdKind) -> bool {
        self.color
    }
}

fn highlight_gleam(input: &str, t: &Palette) -> String {
    let mut out = String::with_capacity(input.len() * 2);
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;

    // A command is the first word of the input and nowhere else, which is what
    // the shell itself reads. Anywhere else the `:` is the one of a type
    // annotation, and the word after it is Gleam.
    let mut start = 0;
    while chars.get(start).is_some_and(|c| c.is_whitespace()) {
        start += 1;
    }
    if chars.get(start) == Some(&':') && chars.get(start + 1).is_some_and(|c| c.is_alphabetic()) {
        out.extend(chars.iter().take_while(|c| c.is_whitespace()));
        out.push_str(t.command);
        out.push(':');
        i = start + 1;
        while let Some(&c) = chars.get(i)
            && (c.is_alphanumeric() || c == '_')
        {
            out.push(c);
            i += 1;
        }
        out.push_str(RESET);
    }

    while let Some(&c) = chars.get(i) {
        if c == '/' && chars.get(i + 1) == Some(&'/') {
            out.push_str(t.comment);
            while let Some(&c) = chars.get(i)
                && c != '\n'
            {
                out.push(c);
                i += 1;
            }
            out.push_str(RESET);
            continue;
        }

        if c == '"' {
            out.push_str(t.string);
            out.push(c);
            i += 1;
            while let Some(&sc) = chars.get(i) {
                out.push(sc);
                i += 1;
                if sc == '\\'
                    && let Some(&escaped) = chars.get(i)
                {
                    out.push(escaped);
                    i += 1;
                } else if sc == '"' {
                    break;
                }
            }
            out.push_str(RESET);
            continue;
        }

        if c.is_ascii_digit() {
            out.push_str(t.number);
            while let Some(&c) = chars.get(i)
                && (c.is_ascii_alphanumeric() || c == '_' || c == '.')
            {
                out.push(c);
                i += 1;
            }
            out.push_str(RESET);
            continue;
        }

        // A letter outside ASCII is in no name the language allows, but it is
        // in the word the user typed. If it were not a word char, what follows
        // it would start a word of its own, and the completion would read that
        // as a keyword.
        if c.is_alphabetic() || c == '_' {
            let mut word = String::new();
            while let Some(&c) = chars.get(i)
                && (c.is_alphanumeric() || c == '_')
            {
                word.push(c);
                i += 1;
            }

            if KEYWORDS.contains(&word.as_str()) {
                out.push_str(t.keyword);
                out.push_str(&word);
                out.push_str(RESET);
            } else if word == "True" || word == "False" || word == "Nil" {
                out.push_str(t.number);
                out.push_str(&word);
                out.push_str(RESET);
            } else if c.is_uppercase() {
                out.push_str(t.type_);
                out.push_str(&word);
                out.push_str(RESET);
            } else if chars.get(i) == Some(&'(') {
                out.push_str(t.function);
                out.push_str(&word);
                out.push_str(RESET);
            } else {
                out.push_str(&word);
            }
            continue;
        }

        if matches!(
            c,
            '+' | '-' | '*' | '/' | '%' | '<' | '>' | '=' | '!' | '|' | '&' | '.'
        ) {
            out.push_str(t.operator);
            out.push(c);
            i += 1;
            while let Some(&c) = chars.get(i)
                && matches!(c, '>' | '=' | '.' | '|' | '&')
            {
                out.push(c);
                i += 1;
            }
            out.push_str(RESET);
            continue;
        }

        out.push(c);
        i += 1;
    }

    out
}

#[derive(Default)]
struct CompleteInputValidator {
    /// The unfinished input. The editor throws it away when the file ends
    /// before the rest of it, and says nothing about it, so the reader keeps a
    /// copy here.
    pending: RefCell<String>,
}

impl Validator for CompleteInputValidator {
    fn validate(&self, ctx: &mut ValidationContext) -> Result<ValidationResult> {
        let result = ask(|keys| validate(keys, ctx.input()));
        *self.pending.borrow_mut() = match result {
            ValidationResult::Incomplete => ctx.input().into(),
            _ => String::new(),
        };
        Ok(result)
    }
}

/// Returns `Valid` if the line the user just ended is the whole input,
/// `Invalid` otherwise, which only the parser can say. The prompt in the
/// browser asks the same function through the `repl_ready` export.
fn validate(keys: &mut dyn Keys, input: &str) -> ValidationResult {
    match keys.enter(input, input.len()) {
        Enter::Run => ValidationResult::Valid(None),
        Enter::Open(_) => ValidationResult::Incomplete,
    }
}

/// Enter: a line accepted, or a line opened at the caret. Where the caret is
/// is part of the question, and the engine answers all of it, so the prompt
/// here and the one in the browser read the key the same way.
struct AutoIndentHandler;

impl ConditionalEventHandler for AutoIndentHandler {
    fn handle(
        &self,
        _evt: &Event,
        _n: RepeatCount,
        _positive: bool,
        ctx: &EventContext,
    ) -> Option<Cmd> {
        match ask(|keys| keys.enter(ctx.line(), ctx.pos())) {
            Enter::Run => None, // rustyline's own Enter, which accepts the line
            Enter::Open(indent) => Some(open_line(&ctx.line()[ctx.pos()..], indent)),
        }
    }
}

/// The edit an Enter that opens a line makes: a newline and `indent` spaces,
/// with the spaces the caret sits in front of taken into that indentation.
/// Left in place they are added to it, and Enter at the start of an indented
/// line pushes that line further in instead of opening a blank one above it.
fn open_line(after: &str, indent: usize) -> Cmd {
    let text = format!("\n{:indent$}", "");
    // More spaces than a repeat count holds is not a line anyone wrote, and
    // inserting is the harmless half of the edit.
    match u16::try_from(after.len() - after.trim_start_matches(' ').len()) {
        Ok(0) | Err(_) => Cmd::Insert(1, text),
        Ok(spaces) => Cmd::Replace(Movement::ForwardChar(spaces), Some(text)),
    }
}

/// Tab indents when only whitespace comes before the caret, and completes
/// otherwise.
/// The text of the caret's line before the caret, and whether that line is a
/// continuation line, one after the first of the input.
fn before_caret<'a>(ctx: &'a EventContext) -> (&'a str, bool) {
    let line = ctx.line();
    let pos = ctx.pos();
    let line_start = line[..pos].rfind('\n').map_or(0, |i| i + 1);
    (&line[line_start..pos], line_start > 0)
}

struct TabHandler;

impl ConditionalEventHandler for TabHandler {
    fn handle(
        &self,
        _evt: &Event,
        _n: RepeatCount,
        _positive: bool,
        ctx: &EventContext,
    ) -> Option<Cmd> {
        let (before, _) = before_caret(ctx);
        if before.chars().all(char::is_whitespace) {
            Some(Cmd::Insert(1, "  ".into()))
        } else {
            Some(Cmd::Complete)
        }
    }
}

/// Backspace takes back a whole level of indentation on a continuation line
/// with only spaces before the caret.
struct SmartBackspace;

impl ConditionalEventHandler for SmartBackspace {
    fn handle(
        &self,
        _evt: &Event,
        _n: RepeatCount,
        _positive: bool,
        ctx: &EventContext,
    ) -> Option<Cmd> {
        let (before, continuation) = before_caret(ctx);
        if continuation && before.len() > 1 && before.bytes().all(|b| b == b' ') {
            let spaces = before.len();
            let remove = if spaces.is_multiple_of(2) { 2 } else { 1 };
            Some(Cmd::Kill(Movement::BackwardChar(remove)))
        } else {
            None
        }
    }
}

/// A closing bracket typed on a continuation line with only spaces before it
/// takes a level of indentation back first. Every kind of bracket costs a level
/// going in, so every kind gives one back.
struct AutoDedent(char);

impl ConditionalEventHandler for AutoDedent {
    fn handle(
        &self,
        _evt: &Event,
        _n: RepeatCount,
        _positive: bool,
        ctx: &EventContext,
    ) -> Option<Cmd> {
        let (before, continuation) = before_caret(ctx);
        if continuation && before.len() >= 2 && before.bytes().all(|b| b == b' ') {
            Some(Cmd::Replace(Movement::BackwardChar(2), Some(self.0.into())))
        } else {
            None
        }
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use indoc::indoc;
    use rustyline::validate::ValidationResult;
    use rustyline::{Cmd, Movement};

    use engine::{
        gleam::WebAssemblyBuild,
        host::HostOptions,
        shell::{Shell, new_shell},
        webassembly::{Io, WebAssemblyEngine, new_repl},
    };

    use crate::repl_reader::{open_line, validate};

    thread_local! {
        static SHELL: RefCell<Shell<WebAssemblyEngine>> = {
            let build = WebAssemblyBuild::empty().expect("compile the library");
            let repl =
                new_repl(build, HostOptions::default(), Io::std()).expect("start the engine");
            RefCell::new(new_shell(repl))
        };
    }

    fn incomplete(input: &str) -> bool {
        SHELL
            .with_borrow_mut(|shell| matches!(validate(shell, input), ValidationResult::Incomplete))
    }

    #[test]
    fn the_spaces_the_caret_sits_in_front_of_go_into_the_indent() {
        // Nothing after the caret, or code: the newline is just inserted.
        assert_eq!(open_line("", 2), Cmd::Insert(1, "\n  ".into()));
        assert_eq!(open_line("let y = 2", 2), Cmd::Insert(1, "\n  ".into()));
        // The caret at the start of a line already written two in: the two
        // spaces are replaced by the indent, so the line stays where it is
        // instead of being pushed to four.
        assert_eq!(
            open_line("  let y = 2", 2),
            Cmd::Replace(Movement::ForwardChar(2), Some("\n  ".into()))
        );
    }

    #[test]
    fn an_input_that_ends_before_what_it_started() {
        assert!(incomplete("use a <-"));
        assert!(incomplete("todo as"));

        assert!(incomplete("case 1 {"));
        assert!(incomplete(indoc! {"
            pub fn f() {
              1"
        }));
        assert!(incomplete("io.println("));
        assert!(incomplete("[1, 2"));
        assert!(incomplete("import gleam/io.{"));
        assert!(incomplete("\"ca\"sa\""));
        assert!(incomplete("let x = \"abc"));
        assert!(incomplete("let x ="));
        assert!(incomplete("1 +"));
        assert!(incomplete("case 1 { 1 ->"));
    }

    #[test]
    fn a_bracket_the_input_only_mentions() {
        assert!(!incomplete("1 + 1 // {"));
        assert!(!incomplete("// {"));
        assert!(!incomplete("1 + 1 // \""));
        assert!(!incomplete("\"{\""));
    }

    #[test]
    fn an_input_that_is_whole_and_does_not_compile() {
        assert!(!incomplete("let x = )"));
        assert!(!incomplete("1 + + 1"));
        assert!(!incomplete("4 + 3 * { 4 - 2 })"));
        assert!(!incomplete("4 + (3 * { 4 - 2 )"));
        assert!(!incomplete("4 + (3 * { [4] - 2 })"));
    }

    #[test]
    fn a_command_is_asked_about_what_it_carries() {
        assert!(incomplete(":type case 1 {"));
        assert!(incomplete(":time [1,"));
        assert!(!incomplete(":quit"));
        assert!(!incomplete(":debug"));
        assert!(!incomplete(":type 1 + 1"));
    }

    #[test]
    fn a_blank_line_ends_an_input_with_nothing_open() {
        // The reader has nothing else to offer. `let x =` has no bracket to
        // type, and what the compiler says about it is the answer the user
        // wants.
        assert!(!incomplete("let x =\n"));
        // With a bracket open it is a blank line inside the input, which is
        // how the user writes a function with two statements.
        assert!(incomplete("case 1 {\n  "));
        assert!(incomplete(indoc! {"
            pub fn f() {
              let x = 1
        "}));
    }

    #[test]
    fn a_whole_input_is_whole() {
        assert!(!incomplete("4 + 3 * { [4] - 2 }"));
        assert!(!incomplete("\"ca\\\"sa\""));
        assert!(!incomplete(""));
        assert!(!incomplete(indoc! {"
            pub fn f() {
              1
            }"
        }));
    }

    #[test]
    fn a_word_a_letter_outside_ascii_is_in_is_still_one_word() {
        use crate::repl_reader::{ONE_DARK, highlight_gleam};
        assert!(highlight_gleam("as", &ONE_DARK).contains(ONE_DARK.keyword));
        assert_eq!(highlight_gleam("\u{e7}as", &ONE_DARK), "\u{e7}as");
        assert_eq!(highlight_gleam("\u{e7}Int", &ONE_DARK), "\u{e7}Int");
        assert_eq!(highlight_gleam("as\u{e7}", &ONE_DARK), "as\u{e7}");
    }

    #[test]
    fn a_command_is_not_gleam_and_is_not_colored_as_gleam() {
        use crate::repl_reader::{ONE_DARK, RESET, highlight_gleam};
        // The `type` of `:type` is not the keyword that declares a type.
        assert_eq!(
            highlight_gleam(":type foo", &ONE_DARK),
            format!("{}:type{RESET} foo", ONE_DARK.command)
        );
        // Only the word at the head of the input, as the other `:` is Gleam's
        // own.
        assert!(!highlight_gleam("let x: Int = 1", &ONE_DARK).contains(ONE_DARK.command));
        assert!(!highlight_gleam("f(a: 1)", &ONE_DARK).contains(ONE_DARK.command));
    }
}
