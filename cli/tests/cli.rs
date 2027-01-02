use engine::shell::welcome_message;
use indoc::{formatdoc, indoc};
use insta::assert_snapshot;

/// The binary under test. A FORCE_COLOR the machine running the tests set for
/// something else would put escape codes in every snapshot here, so it goes.
fn sgleam() -> assert_cmd::Command {
    let mut command = assert_cmd::cargo::cargo_bin_cmd!();
    command.env_remove("FORCE_COLOR");
    command
}

/// Strip the random 8-hex suffix from internal REPL names so snapshot tests
/// are deterministic.
fn strip_repl_suffix(s: &str) -> String {
    let mut result = s.to_string();
    for prefix in [
        "repl_main_",
        "repl_print_",
        "repl_print_binding_",
        "repl_memo_",
        "repl_vals_",
        "repl_value_",
    ] {
        let mut start = 0;
        while let Some(pos) = result[start..].find(prefix) {
            let abs_pos = start + pos;
            let suffix_start = abs_pos + prefix.len();
            if suffix_start + 8 <= result.len()
                && result[suffix_start..suffix_start + 8]
                    .chars()
                    .all(|c| c.is_ascii_hexdigit())
            {
                result.replace_range(suffix_start..suffix_start + 8, "XXXXXXXX");
            }
            start = suffix_start;
        }
    }
    result
}

/// The source of one generated module, out of what `:debug` printed.
fn debug_module<'a>(out: &'a str, name: &str) -> &'a str {
    out.split(&format!("--- {name}.gleam ---"))
        .nth(1)
        .and_then(|rest| rest.split("---").next())
        .unwrap_or_default()
}

// These tests launch the sgleam binary as a subprocess. What a file prints is
// snapshotted in integration.rs; tests that only need Repl's scope go in
// engine/tests/completion.rs.

#[test]
fn repl_smoke_test() {
    let lit = formatdoc! { r#"
        -2
        13
        4.12
        7.0
        True
        "casa"
        Ok(Nil)"#
    };
    assert_eq!(repl_exec(&lit), lit);
}

#[test]
fn repl_bigint() {
    let lit = "781239812731283189237890123781923";
    assert_eq!(repl_exec(lit), lit);
}

#[test]
fn repl_float_to_string() {
    let lit = "[-1.23, -4.0, 1.234, 3.0, 3.0e21, 1.2e-30, -3.0e56, -1.3e-41]";
    assert_eq!(repl_exec(lit), lit);
}

#[test]
fn repl_constructor_types() {
    let lit = formatdoc! { "
        let a = Ok(10)
        a"
    };
    assert_eq!(
        repl_exec(&lit),
        indoc! {"
            Ok(10)
            Ok(10)"
        }
    );
}

#[test]
fn repl_image_by_class() {
    let lit = formatdoc! { r#"
        type T {{ Text(String) }}
        Text("a")"#
    };
    assert_eq!(repl_exec(&lit), "Text(\"a\")");
}

#[test]
fn repl_style_with_module_alias() {
    assert_eq!(
        repl_exec(&formatdoc! {r#"
            import gleam/string
            import sgleam/fill as f
            import sgleam/style as s
            f.red
            [f.red, f.blue]
            let x = f.red
            s.join([f.red, s.stroke_blue])
            string.inspect(f.red)
            import sgleam/fill
            fill.red"#
        }),
        indoc! {r#"
            f.red
            [f.red, f.blue]
            f.red
            s.join([f.red, stroke.blue])
            "fill.red"
            fill.red"#
        }
    );
}

#[test]
fn repl_import() {
    assert_eq!(
        repl_exec(&formatdoc! {r#"
            import gleam/int.{{to_string}}
            to_string(1)"#
        }),
        r#""1""#
    );
    assert_eq!(
        repl_exec(&formatdoc! {"
            import gleam/int.{{to_string}}
            import gleam/int.{{add}}
            import gleam/float.{{to_string}}
            add(1, 2)
            to_string(1.0)"
        }),
        indoc! {r#"
            3
            "1.0""#
        }
    );
    assert_eq!(
        repl_exec(&formatdoc! {r#"
            import gleam/int.{{to_string as its}}
            its(42)"#
        }),
        r#""42""#
    );
    assert_eq!(
        repl_exec(&formatdoc! {r#"
            import gleam/int.{{to_string}}
            fn to_string(_x) {{ "custom" }}
            to_string(1)"#
        }),
        r#""custom""#
    );
    assert_eq!(
        repl_exec(&formatdoc! {r#"
            import gleam/int.{{to_string as its}}
            fn its(_x) {{ "custom" }}
            its(1)"#
        }),
        r#""custom""#
    );
    assert_eq!(
        repl_exec(&formatdoc! {"
            import gleam/option.{{type Option}}
            let x: Option(Int) = option.Some(1)
            x"
        }),
        indoc! {"
            Some(1)
            Some(1)"
        }
    );
    assert_eq!(
        repl_exec(&formatdoc! {"
            import gleam/option.{{type Option}}
            type Option {{ Custom }}
            Custom"
        }),
        "Custom"
    );
    assert_eq!(
        repl_exec(&formatdoc! {r#"
            import gleam/int.{{to_string}}
            import gleam/float as int
            int.to_string(1.5)"#
        }),
        r#""1.5""#
    );
    assert_eq!(
        repl_exec(&formatdoc! {r#"
            import sgleam/internal/system as sys
            sys.unix_time_ms() > 0"#
        }),
        "True"
    );
    assert_eq!(
        repl_exec(&formatdoc! {r#"
            import gleam/int as i
            import gleam/float as f
            i.to_string(1)
            f.to_string(1.0)"#
        }),
        indoc! {r#"
            "1"
            "1.0""#
        }
    );
    assert_eq!(
        repl_exec(&formatdoc! {r#"
            import gleam/int as io
            io.to_string(1)"#
        }),
        r#""1""#
    );
    assert_eq!(
        repl_exec(&formatdoc! {r#"
            import gleam/int as i
            import gleam/int as j
            i.to_string(1)
            j.to_string(2)"#
        }),
        indoc! {r#"
            "1"
            "2""#
        }
    );
}

#[test]
fn repl_import_of_the_input_is_in_scope_for_its_definitions() {
    assert_eq!(
        repl_exec("import gleam/int fn f() { int.to_string(1) } f()"),
        r#""1""#
    );
    assert_eq!(
        repl_exec("import gleam/int.{to_string} fn f() { to_string(2) } f()"),
        r#""2""#
    );
    assert_eq!(
        repl_exec(
            "import gleam/option.{type Option} type Box { Box(Option(Int)) } Box(option.None)"
        ),
        "Box(None)"
    );
    assert_eq!(
        repl_exec(
            "import gleam/int.{max} const m = 3 fn f(x) { case x { n if n > m -> max(n, 0) _ -> 0 } } f(4)"
        ),
        "4"
    );
}

#[test]
fn repl_import_unqualified_survives_alias_shadow() {
    assert_snapshot!(repl_exec(&formatdoc! {r#"
        import gleam/int.{{to_string}}
        import gleam/float as int
        to_string(1)"#
    }));
}

#[test]
fn repl_import_re_import_restores_name() {
    assert_snapshot!(repl_exec(&formatdoc! {r#"
        import gleam/int.{{to_string}}
        import gleam/float as int
        import gleam/int
        int.to_string(1)"#
    }));
}

/// The page has no `:debug`.
#[test]
fn repl_import_shadow_debug() {
    let (out, _) = run_sgleam_cmd_native_only(
        &["repl", "-q"],
        Some(&formatdoc! {r#"
            :debug
            import sgleam/internal/system
            system.unix_time_ms() > 0"#
        }),
    );
    assert_snapshot!(strip_repl_suffix(&out));
}

#[test]
fn repl_import_var_shadows_unqualified() {
    assert_snapshot!(repl_exec(&formatdoc! {r#"
        import gleam/int.{{to_string}}
        to_string(1)
        let to_string = 42
        to_string"#
    }));
}

#[test]
fn repl_import_const_shadows_unqualified() {
    assert_snapshot!(repl_exec(&formatdoc! {r#"
        import gleam/int.{{to_string}}
        to_string(1)
        const to_string = "hi"
        to_string"#
    }));
}

#[test]
fn repl_import_fn_shadows_alias_then_reimport() {
    assert_snapshot!(repl_exec(&formatdoc! {r#"
        import gleam/int
        int.to_string(1)
        fn int() {{ 1 }}
        int()
        import gleam/int
        int.to_string(2)"#}));
}

#[test]
fn repl_import_let_shadows_alias() {
    assert_snapshot!(repl_exec(&formatdoc! {r#"
        import gleam/int
        int.to_string(1)
        let int = 42
        int
        import gleam/int
        int.add(1, 2)"#}));
}

#[test]
fn repl_import_alias_shadows_module() {
    assert_snapshot!(repl_exec(&formatdoc! {r#"
        import gleam/float
        float.to_string(1.5)
        import gleam/int as float
        float.to_string(1)"#}));
}

#[test]
fn repl_import_two_aliases_for_one_module() {
    let (out, err) = run_sgleam_cmd(
        &["repl", "-q"],
        Some(&formatdoc! {r#"
            import gleam/int
            import gleam/int as i
            int.to_string(1)
            i.to_string(2)"#
        }),
    );
    assert_eq!(err, "");
    assert_eq!(
        out,
        indoc! {r#"
            "1"
            "2"
        "#}
    );
}

#[test]
fn repl_import_discard_alias() {
    let (out, err) = run_sgleam_cmd(
        &["repl", "-q"],
        Some(&formatdoc! {r#"
            import gleam/float.{{round}} as _
            round(1.5)
            :type round
            float.round(1.5)"#
        }),
    );
    assert_eq!(
        out,
        indoc! {"
            2
            fn(Float) -> Int
        "}
    );
    assert!(
        err.contains("No module has been found with the name `float`"),
        "{err}"
    );
}

#[test]
fn repl_import_alias_then_unqualified() {
    assert_snapshot!(repl_exec(&formatdoc! {r#"
        import gleam/int as i
        i.to_string(1)
        import gleam/int.{{add}}
        add(2, 3)
        i.to_string(10)"#
    }));
}

#[test]
fn repl_import_unqualified_then_alias() {
    assert_snapshot!(repl_exec(&formatdoc! {r#"
        import gleam/int.{{to_string}}
        to_string(1)
        import gleam/int as i
        i.to_string(2)
        to_string(3)"#
    }));
}

#[test]
fn repl_import_unqualified_type_and_value() {
    assert_eq!(
        repl_exec(&formatdoc! {r#"
            import gleam/uri.{{type Uri, Uri}}
            import gleam/option.{{None}}
            let u: Uri = Uri(None, None, None, None, "/", None, None)
            u.path"#
        }),
        indoc! {r#"
            Uri(scheme: None, userinfo: None, host: None, port: None, path: "/", query: None, fragment: None)
            "/""#
        }
    );
}

#[test]
fn repl_import_type_and_value_from_different_modules() {
    assert_eq!(
        repl_exec(&formatdoc! {"
            import gleam/uri.{{type Uri}}
            import gleam/option.{{Some as Uri}}
            fn f(u: Uri) -> String {{ u.path }}
            Uri(1)"
        }),
        "Some(1)"
    );
}

#[test]
fn repl_import_type_again_keeps_the_value() {
    assert_eq!(
        repl_exec(&formatdoc! {"
            import gleam/option.{{type Option, Some}}
            import gleam/option.{{type Option}}
            let o: Option(Int) = Some(1)
            o"
        }),
        indoc! {"
            Some(1)
            Some(1)"
        }
    );
}

#[test]
fn repl_type_and_imported_value_with_same_name() {
    assert_eq!(
        repl_exec(&formatdoc! {"
            type Foo {{ Bar }}
            import gleam/option.{{Some as Foo}}
            let b: Foo = Bar
            Foo(1)"
        }),
        indoc! {"
            Bar
            Some(1)"
        }
    );
}

#[test]
fn repl_const_shadows_module_name() {
    assert_eq!(
        repl_exec(indoc! {"
            import gleam/list
            const list = 1
            list
            list.length([1, 2])"
        }),
        indoc! {"
            1
            2"
        }
    );
}

#[test]
fn repl_let() {
    assert_eq!(
        repl_exec(indoc! {"
            let x = 10
            x + 1"
        }),
        indoc! {"
            10
            11"
        }
    );
    assert_eq!(repl_exec("let repl_main = 10"), "10");
    assert_eq!(
        repl_exec(indoc! {"
            let #(repl_main, b) = #(1, 2)
            repl_main
            b"
        }),
        indoc! {"
            #(1, 2)
            1
            2"
        }
    );
}

#[test]
fn repl_function_equality() {
    assert_eq!(
        repl_exec(indoc! {"
            fn add(a, b) { a + b }
            fn make() { fn(x: Int) { x } }
            let f = add
            f == add
            let g = make()
            g == make()"
        }),
        indoc! {"
            //fn(a, b) { ... }
            True
            //fn(a) { ... }
            False"
        }
    );
}

#[test]
fn repl_let_of_an_annotated_generic_function() {
    assert_eq!(
        repl_exec(indoc! {r#"
            let n = 10
            let k = fn(x: a) { #(x, n) }
            k(1)
            k("a")
            let j = k
            j(2)
            j == k"#
        }),
        indoc! {r#"
            10
            //fn(a) { ... }
            #(1, 10)
            #("a", 10)
            //fn(a) { ... }
            #(2, 10)
            True"#
        }
    );
}

/// A function that the `let` has alone is made again at each type.
#[test]
fn repl_let_of_a_function_has_several_types() {
    for value in ["fn(x) { [x] }", "list.wrap", "one"] {
        let out = repl_exec(&format!(
            "import gleam/list\nfn one(x) {{ [x] }}\nlet f = {value}\nf(1)\nf(\"a\")\n\
             let g = f\ng(2.5)\n"
        ));
        let values: Vec<_> = out.lines().filter(|line| line.starts_with('[')).collect();
        assert_eq!(values, ["[1]", "[\"a\"]", "[2.5]"], "{value}: {out}");
    }
}

/// Any other value with a function is not, as its expression would run again.
#[test]
fn repl_let_of_a_function_of_an_unknown_type() {
    for (value, type_) in [
        ("make()", "fn(Int) -> Int"),
        ("[fn(x) { x }]", "List(fn(Int) -> Int)"),
        ("#(1, fn(x) { x })", "#(Int, fn(Int) -> Int)"),
    ] {
        let define = "fn make() { echo \"made\" fn(x) { x } }";
        let (out, err) = run_sgleam_cmd(
            &["repl", "-q"],
            Some(&format!("{define}\nlet f = {value}\n")),
        );
        assert!(
            err.contains("error: Incomplete type of a value with functions")
                && err.contains("<repl>:1:9")
                && err.contains(&format!("let f = {value}")),
            "{err}"
        );
        assert!(
            !err.contains("\"made\"") && !out.contains("\"made\""),
            "{out}"
        );
        let out = repl_exec(&format!("{define}\nlet f: {type_} = {value}\nf\n"));
        assert!(out.contains("//fn(a) { ... }"), "{out}");
    }
}

/// A value has several types when it has no function of an unknown type, also when
/// its type can have one.
#[test]
fn repl_external_of_a_builtin_is_an_error() {
    let (out, err) = run_sgleam_cmd(
        &["repl", "-q"],
        Some(indoc! {r#"
            @external(webassembly, "builtins", "nope") fn g() -> Int
            g()
            1 + 1"#
        }),
    );
    assert_eq!(out, "2\n");
    assert!(err.contains("only the standard library can use"), "{err}");
}

/// The limit is on purpose: it shows to the students what a recursion that is not a
/// tail call costs.
#[test]
fn repl_fold_right_of_a_long_list_overflows_the_stack() {
    let out = repl_exec(
        "import gleam/list\nlist.repeat(1, 1_000_000) |> list.fold_right(0, fn(a, b) { a + b })",
    );
    assert!(
        out.starts_with("Stack overflow\n  at fold_right ("),
        "{out}"
    );
}

/// A call of a mock keeps its items as a `Dynamic`.
#[test]
fn repl_call_of_a_mock_with_a_value_of_an_open_type() {
    let out = repl_exec(indoc! {"
        import sgleam/random
        let o = Error(Nil)
        let t: List(Result(Int, Nil)) = [Error(Nil)]
        random.shuffle_returns([o], [o]) == random.shuffle_returns(t, t)
        random.shuffle(random.mock([random.shuffle_returns([o], [o])]), t).0
    "});
    assert_eq!(out, "Error(Nil)\n[Error(Nil)]\nTrue\n[Error(Nil)]");
}

/// The pattern is matched again by each read of a name, where the name that it
/// reads is still the one of before the `let`.
#[test]
fn repl_let_pattern_that_reads_a_name_and_binds_it() {
    let out = repl_exec(indoc! {"
        let n = 8
        let assert <<a:size(n), n:size(a)>> = <<4, 2:4>>
        a
        n
        let assert <<b:size(n), n:size(b), rest:bits>> = <<3:2, 5:3, 1:1>>
        #(b, n, rest)
        const size = 8
        let assert <<c:size(size), size:size(c)>> = <<4, 2:4>>
        #(c, size)
    "});
    assert_eq!(
        out,
        "8\n<<4, 2:size(4)>>\n4\n2\n<<59:size(6)>>\n\
         #(3, 5, <<1:size(1)>>)\n<<4, 2:size(4)>>\n#(4, 2)"
    );
}

#[test]
fn repl_let_of_a_value_whose_type_can_have_a_function() {
    for (value, on) in [
        ("#(NoEv, 1)", "#(On(ID), 1)"),
        ("Cfg(\"x\", NoEv)", "Cfg(\"x\", On(ID))"),
        ("[NoEv]", "[On(ID)]"),
        ("{ echo \"x\" NoEv }", "On(ID)"),
        ("make()", "Cfg(\"m\", On(ID))"),
        ("#(e, 1)", "#(On(ID), 1)"),
        ("Cfg(..c, name: \"y\")", "Cfg(\"y\", On(ID))"),
    ] {
        let out = repl_exec(&format!(
            "type Ev(a) {{ NoEv On(fn(a) -> a) }}
type Cfg(a) {{ Cfg(name: String, ev: Ev(a)) }}
fn make() {{ Cfg(\"m\", NoEv) }}
let e = NoEv
let c = Cfg(\"x\", NoEv)
let v = {value}
v == {}
v == {}
",
            on.replace("ID", "fn(x: Int) { x }"),
            on.replace("ID", "fn(x: String) { x }"),
        ));
        assert!(out.ends_with("False\nFalse"), "{value}: {out}");
    }
    let out = repl_exec("let v = #([], fn(x: Int) { x })\n[1, ..v.0]\n[\"a\", ..v.0]\nv.1(3)\n");
    assert!(out.ends_with("[1]\n[\"a\"]\n3"), "{out}");
}

/// A function of the session makes a function of an unknown type, and a part of the
/// type is in the function of the value at two types.
#[test]
fn repl_let_of_a_function_of_an_unknown_type_in_a_value() {
    for value in [
        "on(fn(x) { x })",
        "#(on, 1)",
        "#([], r)",
        "#([], R(fn(_) { panic }))",
    ] {
        let (_, err) = run_sgleam_cmd(
            &["repl", "-q"],
            Some(&format!(
                "type Ev(a) {{ NoEv On(fn(a) -> a) }}
type R {{ R(f: fn(#(List(Int), R)) -> #(List(String), R)) }}
let on = fn(f) {{ On(f) }}
let r = R(fn(_) {{ panic }})
let v = {value}
"
            )),
        );
        assert!(
            err.contains("error: Incomplete type of a value with functions"),
            "{value}: {err}"
        );
    }
}

#[test]
fn repl_let_pattern_of_an_annotated_generic_function() {
    assert_eq!(
        repl_exec(indoc! {r#"
            let k as v = fn(x: a) -> a { x }
            k(1)
            v("a")
            k == v
            let assert g = fn(x: a) -> a { x }
            g(1)"#
        }),
        indoc! {r#"
            //fn(a) { ... }
            1
            "a"
            True
            //fn(a) { ... }
            1"#
        }
    );
}

/// The size of a part of a bit array reads a name of the session.
#[test]
fn repl_let_pattern_reads_a_size() {
    assert_eq!(
        repl_exec(indoc! {"
            let n = 8
            let assert <<a:size(n), b:size(a), _:bits>> = <<4, 255>>
            a
            b"
        }),
        indoc! {"
            8
            <<4, 255>>
            4
            15"
        }
    );
}

/// The compiler knows the variant of a name in a program, and of a part of it.
#[test]
fn repl_let_keeps_the_variant() {
    assert_eq!(
        repl_exec(indoc! {"
            type Shape { Circle(radius: Int) Square(side: Int) }
            let c = Circle(1)
            c.radius
            case c { Circle(r) -> r }
            let Circle(r) = c
            r
            let Square(s) = Square(4)
            s
            let d = c
            d.radius
            let #(e, n) = #(Square(2), 3)
            e.side + n
            let t = #(Circle(5), [])
            #(t.0.radius, [1, ..t.1])
            let f = fn() { c.radius }
            f()
            type Shape { Tri }
            c.radius"
        }),
        indoc! {"
            Circle(radius: 1)
            1
            1
            Circle(radius: 1)
            1
            Square(side: 4)
            4
            Circle(radius: 1)
            1
            #(Square(side: 2), 3)
            5
            #(Circle(radius: 5), [])
            #(5, [1])
            //fn() { ... }
            1
            1"
        }
    );
}

/// What the compiler does not know in a program is not known here.
#[test]
fn repl_let_of_an_unknown_variant() {
    let (_, err) = run_sgleam_cmd(
        &["repl", "-q"],
        Some(indoc! {"
            type Shape { Circle(radius: Int) Square(side: Int) }
            fn make() { Circle(1) }
            let c = make()
            c.radius"
        }),
    );
    assert!(err.contains("Unknown record field"), "{err}");
}

#[test]
fn repl_check_in_a_let_prints_once() {
    assert_eq!(
        repl_exec(indoc! {"
            import sgleam/check
            let t = { check.eq(1, 2) [] }
            [1, ..t]
            let u = { check.true(panic) [] }
            [1, ..u]"
        }),
        indoc! {"
            Failure at <repl>:1
              Actual  : 1
              Expected: 2
            []
            [1]
            Error at <repl>:1
              `panic` expression evaluated.
            []
            [1]"
        }
    );
}

/// A name that nothing reads yet is not unused.
#[test]
fn repl_let_pattern_does_not_warn() {
    let (out, err) = run_sgleam_cmd(&["repl", "-q"], Some("let #(a, #(b, c)) = #(1, #(2, 3))"));
    assert_eq!(err, "");
    assert_eq!(out, "#(1, #(2, 3))\n");
}

#[test]
fn repl_type_without_constructors() {
    assert_eq!(
        repl_exec(indoc! {"
            type Foo
            type State { Idle Busy(Foo) }
            fn nothing() -> List(Foo) { [] }
            nothing()
            let s = Idle"
        }),
        indoc! {"
            []
            Idle"
        }
    );
}

#[test]
fn repl_let_annotation() {
    assert_eq!(
        repl_exec(indoc! {"
            let e: List(Int) = []
            :type e"
        }),
        indoc! {"
            []
            List(Int)"
        }
    );
    let (out, err) = run_sgleam_cmd(&["repl", "-q"], Some("let w: Float = 1"));
    assert!(
        err.contains(indoc! {"
            Expected type:

                Float"
        }),
        "{err}"
    );
    assert_eq!(out, "");
}

#[test]
fn repl_let_discard() {
    assert_eq!(repl_exec("let _ = True"), "True");
}

#[test]
fn repl_let_pattern() {
    assert_eq!(repl_exec("let #(a, b) = #(True, 1)"), "#(True, 1)");
    assert_eq!(
        repl_exec("let #(a, b) = #(True, 1) a"),
        indoc! {"
            #(True, 1)
            True"
        }
    );
    assert_eq!(
        repl_exec("let #(a, b) = #(True, 1) b"),
        indoc! {"
            #(True, 1)
            1"
        }
    );
}

#[test]
fn repl_let_nested_pattern() {
    assert_eq!(
        repl_exec("let assert #([f, ..r], a) = #([True], 1)"),
        "#([True], 1)"
    );
    assert_eq!(
        repl_exec("let assert #([f, ..r], a) = #([True], 1) f"),
        indoc! {"
            #([True], 1)
            True"
        }
    );
    assert_eq!(
        repl_exec("let assert #([f, ..r], a) = #([True], 1) r"),
        indoc! {"
            #([True], 1)
            []"
        }
    );
    assert_eq!(
        repl_exec("let assert #([f, ..r], a) = #([True], 1) a"),
        indoc! {"
            #([True], 1)
            1"
        }
    );
}

#[test]
fn repl_let_string_prefix_pattern() {
    assert_eq!(
        repl_exec("let assert \"a\" <> rest = \"abc\" rest"),
        indoc! {r#"
            "abc"
            "bc""#
        }
    );
    assert_eq!(
        repl_exec("let assert \"a\" as p <> rest = \"abc\" p rest"),
        indoc! {r#"
            "abc"
            "a"
            "bc""#
        }
    );
    assert_eq!(repl_exec("let assert \"a\" <> _ = \"abc\""), "\"abc\"");
}

#[test]
fn repl_input_stops_at_the_first_error() {
    let (out, err) = run_sgleam_cmd(
        &["repl", "-q"],
        Some(&formatdoc! {r#"
            let x = 1 let y = x + "a" let z = 3
            x
            y
            z"#
        }),
    );
    assert_eq!(
        out,
        indoc! {"
            1
            1
        "}
    );
    assert_eq!(err.matches("Type mismatch").count(), 1, "got: {err}");
    assert_eq!(err.matches("is not in scope").count(), 2, "got: {err}");
}

#[test]
fn repl_input_stops_at_a_runtime_error() {
    let (out, err) = run_sgleam_cmd(
        &["repl", "-q"],
        Some(&formatdoc! {r#"
            let a = 1 panic as "boom" let b = 2
            a
            b"#
        }),
    );
    assert_eq!(
        out,
        indoc! {"
            1
            Error at <repl>:1
              boom
            1
        "}
    );
    assert!(err.contains("`b` is not in scope"), "got: {err}");
}

#[test]
fn repl_stack_overflow_shows_the_frames() {
    let (out, err) = run_sgleam_cmd(
        &["repl", "-q"],
        Some(indoc! {"
            pub fn f(x: Int) -> Int { 1 + f(x + 1) }
            f(1)"
        }),
    );
    assert_eq!(
        out,
        indoc! {"
            Stack overflow
              at f (<repl>:1)
              ...
        "}
    );
    assert_eq!(err, "");
}

/// `g` calls back the function of the later input that it receives.
#[test]
fn repl_stack_overflow_shows_the_lines_of_each_function() {
    let (out, err) = run_sgleam_cmd(
        &["repl", "-q"],
        Some(indoc! {"
            pub fn g(n: Int, k: fn(Int) -> Int) -> Int {
              1 + k(n + 1)
            }
            pub fn f(n: Int) -> Int {
              case n % 3 {
                0 -> 1 + f(n + 1)
                1 -> 2 + f(n + 1)
                _ -> 3 + g(n, f)
              }
            }
            f(0)"
        }),
    );
    assert_eq!(
        out,
        indoc! {"
            Stack overflow
              at f (<repl>:3, 4, 5)
              at g (<repl>:2)
              ...
        "}
    );
    assert_eq!(err, "");
}

/// Ctrl-C once went by message alone, so this panic also said `Interrupted.`.
#[test]
fn repl_panic_saying_interrupted_is_still_a_panic() {
    let (out, err) = run_sgleam_cmd(&["repl", "-q"], Some(r#"panic as "interrupted""#));
    assert_eq!(
        out,
        indoc! {"
            Error at <repl>:1
              interrupted
        "}
    );
    assert_eq!(err, "");
}

#[test]
fn repl_rollback_failed_fn() {
    let (out, err) = run_sgleam_cmd(
        &["repl", "-q"],
        Some(indoc! {r#"
            fn g(a) { a + "x" }
            let y = 2"#
        }),
    );
    assert_eq!(err.matches("Type mismatch").count(), 1, "got: {err}");
    assert_eq!(out.trim(), "2");
}

#[test]
fn repl_rollback_drops_the_values_it_saved() {
    assert_eq!(
        repl_exec(&formatdoc! {r#"
            let a = "hello" let b = bad_name
            let c = 5
            c + 1"#
        }),
        indoc! {r#"
            "hello"
            5
            6"#
        }
    );
}

#[test]
fn repl_binding_that_did_not_run_is_not_bound() {
    let (out, err) = run_sgleam_cmd(
        &["repl", "-q"],
        Some(&formatdoc! {r#"
            let a = 1 let z = bad_name
            let b = {{ panic as "boom" }}
            b"#
        }),
    );
    assert_eq!(
        out,
        indoc! {"
            1
            Error at <repl>:1
              boom
        "}
    );
    assert!(err.contains("`b` is not in scope"), "got: {err}");
}

#[test]
fn repl_binding_that_raised_frees_its_slot_for_the_next() {
    assert_eq!(
        repl_exec(&formatdoc! {r#"
            let x = 1
            let y = {{ panic as "boom" }}
            let y = 10
            y
            x"#
        }),
        indoc! {"
            1
            Error at <repl>:1
              boom
            10
            10
            1"
        }
    );
}

#[test]
fn repl_let_assert() {
    assert_eq!(repl_exec("let assert 2 = 1 + 1"), "2");
    assert_eq!(
        repl_exec("let assert 2 as var = 1 + 1 var"),
        indoc! {"
            2
            2"
        }
    );
}

#[test]
fn repl_let_assert_message() {
    let message = |input: &str| run_sgleam_cmd(&["repl", "-q"], Some(input)).0;
    assert!(
        message(r#"let assert Ok(v) = Error(1) as "what the user wrote""#)
            .contains("  what the user wrote")
    );
    assert!(message(r#"let assert Ok(_) = Error(1) as "discarded""#).contains("  discarded"));
    assert!(
        message(indoc! {r#"
            let m = "from a let"
            let assert Ok(v) = Error(1) as m"#
        })
        .contains("  from a let")
    );
}

#[test]
fn repl_fn_replace_let() {
    assert_eq!(
        repl_exec(&formatdoc! {"
            let a = 1
            fn a() {{ 2 }}
            a()
            let a = 3
            a"
        }),
        indoc! {"
            1
            2
            3
            3"
        }
    );
}

#[test]
fn repl_const_redefine() {
    assert_eq!(
        repl_exec(&formatdoc! {"
            const x = 1
            const x = 2
            x"
        }),
        "2"
    );
}

#[test]
fn repl_type_redefine() {
    assert_eq!(
        repl_exec(&formatdoc! {"
            pub type X {{ A }}
            pub type X {{ B(Int) }}
            B(1)"
        }),
        "B(1)"
    );
    assert_eq!(
        repl_exec(&formatdoc! {"
            type Color {{ Red Green Blue }}
            Red"
        }),
        "Red"
    );
    assert_eq!(
        repl_exec(&formatdoc! {"
            type Val {{ A(Int) }}
            let x = A(42)
            type Val {{ B(String) }}
            x
            :type x"
        }),
        indoc! {"
            A(42)
            A(42)
            repl1.Val"
        }
    );
    let (_, err) = run_sgleam_cmd(
        &["repl", "-q"],
        Some(&formatdoc! {"
            type Val {{ A(Int) }}
            let x = A(42)
            type Val {{ B(String) }}
            fn f(v: Val) {{ v }}
            f(x)"
        }),
    );
    assert!(err.contains("repl1.Val"), "{err}");
}

#[test]
fn repl_type_redefine_keeps_the_old() {
    assert_eq!(
        repl_exec(&formatdoc! {"
            type A(x) {{ MkA(x) }}
            type B {{ MkB(A(Int)) }}
            type A {{ MkA2 }}
            MkB(MkA(1))"
        }),
        "MkB(MkA(1))"
    );
    assert_eq!(
        repl_exec(&formatdoc! {"
            type A(x) {{ A(x) }}
            type B {{ B(A(Int)) }}
            type A {{ A }} type B {{ B(A) }}
            B(A)"
        }),
        "B(A)"
    );
    assert_eq!(
        repl_exec(&formatdoc! {"
            type A(x) {{ MkA(x) }}
            type A {{ MkA2 }}
            let v = MkA(1)
            :type v"
        }),
        indoc! {"
            MkA(1)
            repl1.A(Int)"
        }
    );
    assert_eq!(
        repl_exec(&formatdoc! {"
            type A(x) {{ MkA(x) }}
            fn f(v: A(Int)) {{ v }}
            type A {{ MkA2 }}
            f(MkA(1))"
        }),
        "MkA(1)"
    );
    assert_eq!(
        repl_exec(&formatdoc! {"
            type A {{ MkA(B) }} type B {{ MkB(Int) }}
            type B {{ MkB2 }}
            MkA(MkB(1))"
        }),
        "MkA(MkB(1))"
    );
    assert_eq!(
        repl_exec(&formatdoc! {"
            type A(x) {{ A(x) }}
            let v = A(1)
            type A {{ A }} fn f() {{ A }}
            v
            f()"
        }),
        indoc! {"
            A(1)
            A(1)
            A"
        }
    );
}

#[test]
fn repl_fn_redefine_keeps_the_old() {
    assert_eq!(
        repl_exec(&formatdoc! {"
            fn g() {{ 1 }}
            fn h() {{ g() * 10 }}
            fn g() {{ 100 }}
            h()
            g()"
        }),
        indoc! {"
            10
            100"
        }
    );
    assert_eq!(
        repl_exec(&formatdoc! {"
            fn g() {{ 1 }}
            fn g() {{ 2 }}
            import repl1
            repl1.g()"
        }),
        "1"
    );
    assert_eq!(
        repl_exec(&formatdoc! {"
            fn even(n) {{ case n {{ 0 -> True _ -> odd(n - 1) }} }} fn odd(n) {{ case n {{ 0 -> False _ -> even(n - 1) }} }}
            even(10)"
        }),
        "True"
    );
}

#[test]
fn repl_the_module_of_an_input_needs_no_import() {
    assert_eq!(
        repl_exec(&formatdoc! {"
            fn g() {{ 1 }}
            fn g() {{ 2 }}
            #(repl1.g(), g())"
        }),
        "#(1, 2)"
    );
    assert_eq!(
        repl_exec(&formatdoc! {"
            type T {{ A }}
            type T {{ A }}
            let y: repl1.T = repl1.A
            y"
        }),
        indoc! {"
            A
            A"
        }
    );
    assert_eq!(
        repl_exec(&formatdoc! {"
            let x = 1
            let x = 2
            #(repl1.x(), x)"
        }),
        indoc! {"
            1
            2
            #(1, 2)"
        }
    );
    assert_eq!(
        repl_exec(&formatdoc! {"
            fn q() {{ 1 }} let x = 1
            let x = 2
            #(repl1_1_vals.x(), x)"
        }),
        indoc! {"
            1
            2
            #(1, 2)"
        }
    );
    assert_eq!(
        repl_exec(&formatdoc! {"
            import gleam/int fn q() {{ 1 }} let x = 1
            let x = 2
            #(repl1_2_vals.x(), x)"
        }),
        indoc! {"
            1
            2
            #(1, 2)"
        }
    );
    assert_eq!(
        repl_exec(&formatdoc! {"
            fn g() {{ 1 }}
            import gleam/int as repl1
            repl1.to_string(9)"
        }),
        "\"9\""
    );
}

// What follows are the transcripts of docs/repl-redefinition.md: what changes
// here has to change there.

#[test]
fn doc_a_value_outlives_the_type_it_holds() {
    assert_eq!(
        repl_exec(&formatdoc! {"
            type T {{ A B }}
            let x = A
            type T {{ C }}
            :type x"
        }),
        indoc! {"
            A
            repl1.T"
        }
    );
}

#[test]
fn doc_the_old_and_the_new_do_not_mix() {
    let (_, err) = run_sgleam_cmd(
        &["repl", "-q"],
        Some(&formatdoc! {"
            type T {{ A B }}
            let x = A
            type T {{ C }}
            fn f(v: T) {{ v }}
            f(x)"
        }),
    );
    assert!(
        err.contains(indoc! {"
            Expected type:

                T

            Found type:

                repl1.T"
        }),
        "{err}"
    );
}

#[test]
fn doc_a_redefinition_does_not_reach_back() {
    assert_eq!(
        repl_exec(&formatdoc! {"
            let x = 1
            fn f(y) {{ x + y }}
            let x = 100
            f(1)"
        }),
        indoc! {"
            1
            100
            2"
        }
    );
    assert_eq!(
        repl_exec(&formatdoc! {"
            fn g(n) {{ n + 1 }}
            fn h(n) {{ g(n) * 10 }}
            fn g(n) {{ n + 100 }}
            h(1)"
        }),
        "20"
    );
}

#[test]
fn doc_mutual_recursion_across_inputs_is_unbound() {
    let (_, err) = run_sgleam_cmd(
        &["repl", "-q"],
        Some("fn even(n) { case n { 0 -> True _ -> odd(n - 1) } }"),
    );
    assert!(
        err.contains("The name `odd` is not in scope here."),
        "{err}"
    );
    let (_, err) = run_sgleam_cmd(&["repl", "-q"], Some("type A { MkA(B) }"));
    assert!(err.contains("Unknown type"), "{err}");
}

#[test]
fn doc_a_fn_cannot_read_a_let_of_its_own_input() {
    let (out, err) = run_sgleam_cmd(
        &["repl", "-q"],
        Some(indoc! {"
            let x = 1 fn f() { x }
            x"
        }),
    );
    assert_eq!(out, "");
    assert_eq!(err.matches("is not in scope").count(), 2, "got: {err}");
}

#[test]
fn repl_error_type_beside_type() {
    let (_, err) = run_sgleam_cmd(&["repl", "-q"], Some("type A { A } type B { B(A(Int)) }"));
    assert_snapshot!(strip_repl_suffix(&err));
}

#[test]
fn repl_const_replace_let() {
    assert_eq!(
        repl_exec(&formatdoc! {"
            let x = 1
            const x = 2
            x"
        }),
        indoc! {"
            1
            2"
        }
    );
}

#[test]
fn repl_let_replace_const() {
    assert_eq!(
        repl_exec(&formatdoc! {"
            const x = 1
            let x = 2
            x"
        }),
        indoc! {"
            2
            2"
        }
    );
}

#[test]
fn repl_let_shadows_a_const_another_const_uses() {
    let (out, err) = run_sgleam_cmd(
        &["repl", "-q"],
        Some(&formatdoc! {"
            const a = 1
            const b = a
            let a = 5
            b
            a"
        }),
    );
    assert_eq!(err, "");
    assert_eq!(
        out,
        indoc! {"
            5
            1
            5
        "}
    );
}

#[test]
fn repl_let_shadows_an_import_a_const_uses() {
    let (out, err) = run_sgleam_cmd(
        &["repl", "-q"],
        Some(&formatdoc! {"
            import gleam/int.{{to_string}}
            const f = to_string
            let to_string = 5
            f(1)
            to_string"
        }),
    );
    assert_eq!(err, "");
    assert_eq!(
        out,
        indoc! {r#"
            5
            "1"
            5
        "#}
    );
}

#[test]
fn repl_const_redefined_keeps_the_value_of_who_used_it() {
    let (out, err) = run_sgleam_cmd(
        &["repl", "-q"],
        Some(&formatdoc! {"
            const a = 1
            const b = a
            const a = 99
            b
            a"
        }),
    );
    assert_eq!(err, "");
    assert_eq!(
        out,
        indoc! {"
            1
            99
        "}
    );
}

#[test]
fn repl_const_can_use_a_repl_type() {
    assert_eq!(
        repl_exec(&formatdoc! {"
            type Color {{ Red Green }}
            const c = Red
            c"
        }),
        "Red"
    );
}

#[test]
fn repl_const_can_use_a_fn() {
    assert_eq!(
        repl_exec(&formatdoc! {"
            fn g() {{ 1 }}
            const h = g
            h()"
        }),
        "1"
    );
}

#[test]
fn repl_const_survives_a_name_taken_over() {
    assert_eq!(
        repl_exec(&formatdoc! {"
            const a = 1
            const b = 2
            let a = 5
            const c = b
            c"
        }),
        indoc! {"
            5
            2"
        }
    );
}

#[test]
fn repl_const_redefine_keeps_the_others() {
    assert_eq!(
        repl_exec(&formatdoc! {"
            const a = 1
            const b = 2
            const a = 9
            const d = b
            d
            a"
        }),
        indoc! {"
            2
            9"
        }
    );
}

#[test]
fn repl_const_must_be_a_constant_expression() {
    let (_, err) = run_sgleam_cmd(&["repl", "-q"], Some("const bad = int.to_string(1)"));
    assert!(
        err.contains("Functions can only be called within other functions"),
        "{err}"
    );
    assert!(err.contains("const bad = int.to_string(1)"), "{err}");
}

#[test]
fn repl_const_cannot_reference_a_runtime_value() {
    let out = repl_exec(&formatdoc! {"
        let y = 1
        const c = y
        y"
    });
    assert_eq!(
        out,
        indoc! {"
            1
            `y` is a variable, not a constant. A constant can only use literals, other constants and functions.
            1"
        }
    );
    assert_eq!(
        repl_exec(&formatdoc! {"
            let option = 1
            import gleam/option
            const c = option.None
            c"
        }),
        indoc! {"
            1
            None"
        }
    );
}

#[test]
fn repl_const_reads_a_name_its_own_input_defines() {
    assert_eq!(
        repl_exec(indoc! {"
            let x = 1
            const x = 2 const y = x
            y"
        }),
        indoc! {"
            1
            2"
        }
    );
    assert_eq!(
        repl_exec(indoc! {"
            let x = 1
            import gleam/int.{max as x} const y = x
            y(1, 2)"
        }),
        indoc! {"
            1
            2"
        }
    );
}

#[test]
fn repl_fn() {
    assert_eq!(
        repl_exec(indoc! {"
            fn f(a) { a + 1 }
            f(1)"
        }),
        "2"
    );
}

#[test]
fn repl_fn_redefine() {
    assert_eq!(
        repl_exec(&formatdoc! {"
            fn f() {{ 1 }}
            fn g() {{ f() }}
            fn f() {{ 2 }}
            g()
            f()"
        }),
        indoc! {"
            1
            2"
        }
    );
}

#[test]
fn repl_fn_attributes() {
    let (out, err) = run_sgleam_cmd(
        &["repl", "-q"],
        Some(&formatdoc! {r#"
            @deprecated("use g") fn f() {{ 1 }}
            f()"#
        }),
    );
    assert_eq!(out.trim(), "1");
    assert!(err.contains("This value has been deprecated"), "{err}");
}

#[test]
fn repl_defines_a_name_the_other_namespace_holds() {
    assert_eq!(
        repl_exec(&formatdoc! {"
            import gleam/option.{{type Option, Some}}
            type Some {{ Wrapped(Int) }} fn f() {{ Some(1) }}
            f()"
        }),
        "Some(1)"
    );
    assert_eq!(
        repl_exec(&formatdoc! {"
            import gleam/option.{{type Option, Some}}
            type Foo {{ Option }} fn g(x: Option(Int)) {{ x }}
            g(Some(1))"
        }),
        "Some(1)"
    );
}

#[test]
fn repl_fn_redefine_recursive() {
    assert_eq!(
        repl_exec(&formatdoc! {"
            fn f(n) {{ 100 }}
            fn f(n) {{ case n {{ 0 -> 0 _ -> f(n - 1) + 1 }} }}
            f(3)"
        }),
        "3"
    );
}

#[test]
fn repl_value_in_guard() {
    assert_eq!(
        repl_exec(&formatdoc! {"
            let x = 5
            fn f(n) {{ case n {{ m if m == x -> 1 _ -> 0 }} }}
            f(5)
            f(1)"
        }),
        indoc! {"
            5
            1
            0"
        }
    );
}

#[test]
fn repl_stored_value_runs_once() {
    assert_eq!(
        repl_exec(&formatdoc! {r#"
            let x = echo "side"
            x
            fn f() {{ x }}
            f()"#
        }),
        indoc! {r#"
            <repl>:1
            "side"
            "side"
            "side"
            "side""#
        }
    );
}

#[test]
fn repl_a_name_a_body_already_has_is_not_bound_again() {
    assert_eq!(
        repl_exec(&formatdoc! {"
            let x = 1
            fn f(x) {{ x }}
            f(9)
            fn g() {{ let x = 2 x }}
            g()"
        }),
        indoc! {"
            1
            9
            2"
        }
    );
}

#[test]
fn repl_warns_inside_a_body_it_wrote_into() {
    let (_, err) = run_sgleam_cmd(
        &["repl", "-q"],
        Some(indoc! {"
            let z = 5
            fn f() {
              let a = 1
              z
            }"
        }),
    );
    assert_snapshot!(strip_repl_suffix(&err));
}

#[test]
fn repl_const_in_guard_reaches_what_it_names() {
    assert_eq!(
        repl_exec(&formatdoc! {"
            type T {{ A B }}
            const c = A
            let y = A
            case y {{ z if z == c -> \"eq\" _ -> \"ne\" }}"
        }),
        indoc! {r#"
            A
            "eq""#
        }
    );
    assert_eq!(
        repl_exec(&formatdoc! {"
            type T {{ A B }}
            type P {{ P(T) }}
            const c = P(A)
            const d = c
            let y = P(A)
            case y {{ z if z == d -> \"eq\" _ -> \"ne\" }}"
        }),
        indoc! {r#"
            P(A)
            "eq""#
        }
    );
    assert_eq!(
        repl_exec(&formatdoc! {"
            type T {{ A B }}
            type T {{ A B }}
            const c = repl1.A
            let y = repl1.A
            case y {{ z if z == c -> \"eq\" _ -> \"ne\" }}"
        }),
        indoc! {r#"
            A
            "eq""#
        }
    );
}

#[test]
fn repl_const_update_in_guard_reaches_its_constructor() {
    let out = out_in_dir(
        &[(
            "u.gleam",
            indoc! {"
                pub type P {
                  P(a: Int, b: Int)
                }

                pub const base = P(1, 2)
            "},
        )],
        &["repl", "-q", "u.gleam"],
        Some(&formatdoc! {"
            import u.{{type P, P, base}}
            const c = P(..base, b: 3)
            let y = P(1, 3)
            case y {{ z if z == c -> \"eq\" _ -> \"ne\" }}
        "}),
    );

    assert_eq!(
        out,
        indoc! {r#"
            P(a: 1, b: 3)
            "eq"
        "#}
    );
}

/// A file that is not a module is refused, and the REPL does not start
/// without it.
#[test]
fn repl_refuses_a_file_that_is_not_a_module() {
    let output = run_in_dir(
        &[("gleam.gleam", "pub fn f() { 1 }\n")],
        &["repl", "-q", "gleam.gleam"],
        Some("f()"),
    );
    let err = String::from_utf8_lossy(&output.stderr);
    assert!(!output.status.success(), "stderr: {err}");
    assert!(err.contains("not a module"), "stderr: {err}");
}

#[test]
fn repl_const_of_a_user_module_in_guard() {
    let out = out_in_dir(
        &[(
            "v.gleam",
            indoc! {"
                pub type P {
                  P(Int)
                }

                pub const c = P(1)
            "},
        )],
        &["repl", "-q", "v.gleam"],
        Some(&formatdoc! {"
            let y = c
            case y {{ z if z == c -> \"eq\" _ -> \"ne\" }}
        "}),
    );

    assert_eq!(
        out,
        indoc! {r#"
            P(1)
            "eq"
        "#}
    );
}

// The inlined value of a const names its record constructors as the module
// that defines the const does, and the two tests below are the shapes where no
// import of the generated module can give that name a meaning: the compiler
// itself has to write the constructor the way the module reading the const
// spells it.

#[test]
fn repl_const_naming_a_qualified_value_in_guard() {
    let out = out_in_dir(
        &[
            (
                "q.gleam",
                indoc! {"
                    pub type T {
                      A
                      B
                    }
                "},
            ),
            (
                "wq.gleam",
                indoc! {"
                    import q

                    pub const o = q.A
                "},
            ),
        ],
        &["repl", "-q", "wq.gleam"],
        Some(&formatdoc! {"
            let y = o
            case y {{ z if z == o -> \"eq\" _ -> \"ne\" }}
        "}),
    );

    assert_eq!(
        out,
        indoc! {r#"
            A
            "eq"
        "#}
    );
}

#[test]
fn repl_const_naming_a_value_the_session_cannot_reach_in_guard() {
    let out = out_in_dir(
        &[
            (
                "w.gleam",
                indoc! {"
                    pub type P {
                      P(Int)
                    }
                "},
            ),
            (
                "wu.gleam",
                indoc! {"
                    import w.{P}

                    pub const c = P(1)
                "},
            ),
        ],
        &["repl", "-q", "wu.gleam"],
        Some(&formatdoc! {"
            let y = c
            case y {{ z if z == c -> \"eq\" _ -> \"ne\" }}
        "}),
    );

    assert_eq!(
        out,
        indoc! {r#"
            P(1)
            "eq"
        "#}
    );
}

#[test]
fn repl_const_naming_a_constant_of_another_module_in_guard() {
    let out = out_in_dir(
        &[
            (
                "k.gleam",
                indoc! {"
                    pub type T {
                      A
                      B
                    }

                    pub const a = A
                "},
            ),
            (
                "wk.gleam",
                indoc! {"
                    import k

                    pub const c = k.a
                "},
            ),
        ],
        &["repl", "-q", "wk.gleam"],
        Some(&formatdoc! {"
            let y = c
            case y {{ z if z == c -> \"eq\" _ -> \"ne\" }}
        "}),
    );

    assert_eq!(
        out,
        indoc! {r#"
            A
            "eq"
        "#}
    );
}

#[test]
fn repl_const_naming_a_private_constant_of_another_module_in_guard() {
    let out = out_in_dir(
        &[(
            "p.gleam",
            indoc! {"
                pub type T {
                  A
                  B
                }

                const a = A

                pub const c = a
            "},
        )],
        &["repl", "-q", "p.gleam"],
        Some(&formatdoc! {"
            let y = c
            case y {{ z if z == c -> \"eq\" _ -> \"ne\" }}
        "}),
    );

    assert_eq!(
        out,
        indoc! {r#"
            A
            "eq"
        "#}
    );
}

#[test]
fn repl_loads_the_modules_the_file_imports() {
    let out = out_in_dir(
        &[
            (
                "util/mat.gleam",
                indoc! {"
                    pub fn double(x: Int) -> Int {
                      x * 2
                    }
                "},
            ),
            (
                "main.gleam",
                indoc! {"
                    import util/mat

                    pub fn main() {
                      mat.double(21)
                    }
                "},
            ),
        ],
        &["repl", "-q", "main.gleam"],
        Some(indoc! {"
            main()
            import util/mat
            mat.double(1)
        "}),
    );

    assert_eq!(
        out,
        indoc! {"
            42
            2
        "}
    );
}

/// The page has no `:debug`.
#[test]
fn repl_imports_only_what_the_input_writes() {
    let (out, _) = run_sgleam_cmd_native_only(
        &["repl", "-q"],
        Some(indoc! {"
            :debug
            fn untouched() { 1 }
            let x = 2
            x + 1
            untouched()"
        }),
    );
    let expr = debug_module(&out, "repl3_1");
    assert!(expr.contains("import repl2.{x}"), "{expr}");
    assert!(!expr.contains("untouched"), "{expr}");
    assert!(debug_module(&out, "repl4_1").contains("untouched"), "{out}");
}

/// The page has no `:debug`.
#[test]
fn repl_imports_only_the_types_the_input_writes() {
    let (out, _) = run_sgleam_cmd_native_only(
        &["repl", "-q"],
        Some(indoc! {"
            :debug
            type T { A }
            type U { B }
            let x: T = A"
        }),
    );
    let expr = debug_module(&out, "repl3_1");
    assert!(expr.contains("import repl1.{type T}"), "{expr}");
    assert!(!expr.contains("type U"), "{expr}");
}

/// Gleam reads a `-` at the start of a line as the operator of the line before.
#[test]
fn repl_expression_that_starts_with_a_minus() {
    let out = repl_exec("let x = 1\n-x\n:type -x\n-x + 3");
    assert_eq!(out, "1\n-1\nInt\n2");
}

#[test]
fn repl_fn_calling_fn() {
    assert_eq!(
        repl_exec(&formatdoc! {"
            fn double(n) {{ n * 2 }}
            fn quadruple(n) {{ double(double(n)) }}
            quadruple(3)"
        }),
        "12"
    );
    assert_eq!(
        repl_exec(indoc! {"
            fn is_even(n) { case n { 0 -> True _ -> is_odd(n - 1) } } fn is_odd(n) { case n { 0 -> False _ -> is_even(n - 1) } }
            is_even(4)
            is_odd(3)"
        }),
        indoc! {"
            True
            True"
        }
    );
}

#[test]
fn repl_fn_main() {
    assert_eq!(
        repl_exec(indoc! {"
            fn main() { 10 }
            main()"
        }),
        "10"
    );
}

#[test]
fn repl_generic_fn() {
    assert_eq!(
        repl_exec(indoc! {"
            import gleam/list
            fn keep(_) { True }
            list.filter([1, 2], keep)"
        }),
        "[1, 2]"
    );
    assert_eq!(
        repl_exec(indoc! {"
            import gleam/list
            let keep = fn (_) { True }
            list.filter([1, 2], keep)"
        }),
        indoc! {"
            //fn(a) { ... }
            [1, 2]"
        }
    );
}

#[test]
fn repl_anonymous_fn() {
    assert_eq!(repl_exec("fn () { 1 }"), "//fn() { ... }");
}

#[test]
fn repl_fn_capture() {
    assert_eq!(
        repl_exec(&formatdoc! { r#"
            let a = 1
            let b = 2
            fn fun(a) {{
                a + b
            }}
            fun(10)
            "#
        }),
        indoc! {"
            1
            2
            12"
        }
    );
}

#[test]
fn repl_use() {
    assert_eq!(
        repl_exec(indoc! {"
            import gleam/result
            use x <- result.try(Ok(10))
            Ok(x)"
        }),
        "use statements are not supported outside blocks."
    );
    assert_eq!(
        repl_exec(indoc! {"
            import gleam/result
            {use x <- result.try(Ok(10))
            Ok(x)}"
        }),
        "Ok(10)"
    );
}

#[test]
fn repl_quit() {
    assert_eq!(
        repl_exec(indoc! {"
            :quit
            10"
        }),
        ""
    );
}

#[test]
fn repl_error_expr() {
    let (_, err) = run_sgleam_cmd(&["repl", "-q"], Some("a"));
    assert_snapshot!(strip_repl_suffix(&err));
}

#[test]
fn repl_error_let() {
    let (_, err) = run_sgleam_cmd(&["repl", "-q"], Some(r#"let x = 1 + "a""#));
    assert_snapshot!(strip_repl_suffix(&err));
}

#[test]
fn repl_error_let_annotation() {
    let (_, err) = run_sgleam_cmd(&["repl", "-q"], Some("let x: String = 2"));
    assert_snapshot!(strip_repl_suffix(&err));
}

#[test]
fn repl_error_const() {
    let (_, err) = run_sgleam_cmd(&["repl", "-q"], Some(r#"const x: Int = "a""#));
    assert_snapshot!(strip_repl_suffix(&err));
}

#[test]
fn repl_error_type() {
    let (_, err) = run_sgleam_cmd(&["repl", "-q"], Some("type T { T(Nope) }"));
    assert_snapshot!(strip_repl_suffix(&err));
}

#[test]
fn repl_error_fn_body() {
    let (_, err) = run_sgleam_cmd(&["repl", "-q"], Some(r#"fn f(a) { a + "x" }"#));
    assert_snapshot!(strip_repl_suffix(&err));
}

#[test]
fn repl_error_over_a_definition_head() {
    let (_, err) = run_sgleam_cmd(&["repl", "-q"], Some("fn f() { 1 } fn f() { 2 }"));
    assert_snapshot!(strip_repl_suffix(&err));
}

#[test]
fn repl_error_fn_head_with_stored_value() {
    let (_, err) = run_sgleam_cmd(
        &["repl", "-q"],
        Some(&formatdoc! {"
            let z = 5
            fn f(x: Nope) {{ x + z }}"
        }),
    );
    assert_snapshot!(strip_repl_suffix(&err));
}

#[test]
fn repl_error_multiline_fn() {
    let (_, err) = run_sgleam_cmd(
        &["repl", "-q"],
        Some(&formatdoc! {"
            let z = 5
            fn f(x) {{
              let a = 1
              x + z + a + nope
            }}"
        }),
    );
    assert_snapshot!(strip_repl_suffix(&err));
}

#[test]
fn repl_error_syntax() {
    let (_, err) = run_sgleam_cmd(&["repl", "-q"], Some("let x = )"));
    assert_snapshot!(strip_repl_suffix(&err));
}

/// The repl reads the input as typed: a diagnostic points where the user
/// wrote, spaces in front included.
#[test]
fn repl_error_points_into_the_input_as_typed() {
    let (_, err) = run_sgleam_cmd(&["repl", "-q"], Some("   let x = )"));
    assert!(err.contains("<repl>:1:10"), "{err}");
}

#[test]
fn repl_unknown_command() {
    let (out, _) = run_sgleam_cmd(
        &["repl", "-q"],
        Some(indoc! {"
            :typ x
            :type
            :quit now"
        }),
    );
    assert_snapshot!(strip_repl_suffix(&out));
}

/// The shell takes two colons for the code of a language, such as C++, so it is
/// the compiler that refuses them.
#[test]
fn repl_two_colons_are_no_command() {
    let (out, err) = run_sgleam_cmd(&["repl", "-q"], Some("::abc"));
    assert_eq!(out, "");
    assert!(err.contains("Syntax error"), "got: {err}");
}

#[test]
fn repl_input_the_file_ends_in_the_middle_of() {
    let (_, err) = run_sgleam_cmd(
        &["repl", "-q"],
        Some(indoc! {"
            let x = 1
            case x {"
        }),
    );
    assert_snapshot!(strip_repl_suffix(&err));
}

// The reader's own rules, run on both backends: the wasm wrapper reads a line
// the same way the native one does, or these three come out as different
// inputs there.

/// An input with nothing open that the reader goes on reading all the same:
/// the brackets are balanced and `1 +` is unfinished.
#[test]
fn repl_input_that_ends_with_no_bracket_open() {
    assert_eq!(
        repl_exec(indoc! {"
            1 +
            2"
        }),
        "3"
    );
}

/// The way out of an input that will not close. Without it the input above
/// swallows the `1 + 1` below, which never runs.
#[test]
fn repl_blank_line_ends_an_input_with_nothing_open() {
    assert_eq!(
        repl_exec(indoc! {"
            let x =

            1 + 1"
        }),
        "2"
    );
}

/// And with a bracket open it is a blank line inside the input, which is how
/// the user writes a function with two statements.
#[test]
fn repl_blank_line_inside_a_block_is_part_of_the_input() {
    assert_eq!(
        repl_exec(indoc! {"
            pub fn f() {
              let x = 1

              x
            }
            f()"
        }),
        "1"
    );
}

#[test]
fn repl_error_assert() {
    let (_, err) = run_sgleam_cmd(&["repl", "-q"], Some(r#"assert 1 == "a""#));
    assert_snapshot!(strip_repl_suffix(&err));
}

#[test]
fn repl_error_type_cmd() {
    let (_, err) = run_sgleam_cmd(&["repl", "-q"], Some(":type nope"));
    assert_snapshot!(strip_repl_suffix(&err));
}

#[test]
fn repl_error_import_item() {
    let (_, err) = run_sgleam_cmd(&["repl", "-q"], Some("import gleam/int.{nope}"));
    assert_snapshot!(strip_repl_suffix(&err));
}

#[test]
fn repl_error_import_item_among_others() {
    let (_, err) = run_sgleam_cmd(&["repl", "-q"], Some("import gleam/int.{to_string, nope}"));
    assert_snapshot!(strip_repl_suffix(&err));
}

#[test]
fn repl_error_import_module() {
    let (_, err) = run_sgleam_cmd(&["repl", "-q"], Some("import gleam/nope"));
    assert_snapshot!(strip_repl_suffix(&err));
}

#[test]
fn repl_assert_failure() {
    let (out, _) = run_sgleam_cmd(
        &["repl", "-q"],
        Some(&formatdoc! {r#"
            fn f(x, y) {{ x > y }}
            let a = False
            let n = 1
            assert n == 2
            assert a || a
            assert True && a
            assert f(1, 2)
            let assert Ok(v) = Error("boom")"#
        }),
    );
    assert_snapshot!(strip_repl_suffix(&out));
}

#[test]
fn repl_warning() {
    let (_, err) = run_sgleam_cmd(&["repl", "-q"], Some("assert 1 == 1"));
    assert_snapshot!(strip_repl_suffix(&err));
}

#[test]
fn repl_warns_about_what_the_user_wrote() {
    let (_, err) = run_sgleam_cmd(
        &["repl", "-q"],
        Some(indoc! {"
            fn f() {
              let a = 1
              todo
            }"
        }),
    );
    assert_snapshot!(strip_repl_suffix(&err));
}

#[test]
fn repl_warns_once_about_a_pattern_it_copies() {
    let (_, err) = run_sgleam_cmd(
        &["repl", "-q"],
        Some(indoc! {"
            let assert x = 1
            x"
        }),
    );
    assert_snapshot!(strip_repl_suffix(&err));
}

#[test]
fn repl_does_not_warn_about_its_own_scaffolding() {
    let (_, err) = run_sgleam_cmd(
        &["repl", "-q"],
        Some(indoc! {"
            import gleam/int
            import gleam/list.{length}
            let x = 1
            x"
        }),
    );
    assert_eq!(err, "");
}

#[test]
fn repl_let_result_does_not_warn() {
    let (_, err) = run_sgleam_cmd(&["repl", "-q"], Some("let r = Ok(1)"));
    assert_eq!(err, "");
}

#[test]
fn repl_error_let_pattern() {
    let (_, err) = run_sgleam_cmd(&["repl", "-q"], Some("let assert Ok(v) = 1"));
    assert_snapshot!(strip_repl_suffix(&err));
}

#[test]
fn repl_no_collision_with_internal_names() {
    assert_eq!(
        repl_exec(&formatdoc! {"
            let repl_print = 10
            repl_print
            1 + 2"}),
        indoc! {"
            10
            10
            3"
        }
    );
    assert_eq!(
        repl_exec(&formatdoc! {"
            let repl_save = 10
            let x = 1
            x"}),
        indoc! {"
            10
            1
            1"
        }
    );
    assert_eq!(
        repl_exec(&formatdoc! {"
            fn repl_print(x) {{ x + 1 }}
            repl_print(10)"}),
        "11"
    );
    assert_eq!(
        repl_exec(indoc! {"
            let repl_main = 42
            repl_main"
        }),
        indoc! {"
            42
            42"
        }
    );
}

#[test]
fn repl_error_multiline_expr() {
    let (_, err) = run_sgleam_cmd(
        &["repl", "-q"],
        Some(&formatdoc! {"
            1 + 2
            a"}),
    );
    assert_snapshot!(strip_repl_suffix(&err));
}

/// The page has no `:debug`.
#[test]
fn repl_debug() {
    let (out, _) = run_sgleam_cmd_native_only(
        &["repl", "-q"],
        Some(indoc! {"
            :debug
            let x = 1
            :debug
            let y = 2"
        }),
    );
    assert!(
        out.contains("--- repl1_1.gleam ---"),
        "expected generated code header"
    );
    assert!(
        out.contains("pub fn repl_vals_"),
        "expected repl_vals in generated code"
    );
    assert!(out.lines().any(|l| l == "1"), "{out}");
    assert!(
        !out.contains("repl2_1.gleam"),
        "expected no generated code after :debug off"
    );
    assert!(out.lines().any(|l| l == "2"), "{out}");
}

#[test]
fn repl_type_cmd() {
    assert_eq!(repl_exec(":type 10"), "Int");
    assert_eq!(repl_exec(":type let a = True"), "Bool");
    let (out, err) = run_sgleam_cmd(
        &["repl", "-q"],
        Some(indoc! {"
            :type let x = 10
            x"
        }),
    );
    assert_eq!(out.trim(), "Int");
    assert!(
        err.contains("is not in scope"),
        "expected error for undefined x, got: {err}"
    );
    assert_eq!(
        repl_exec(indoc! {"
            import gleam/int
            :type int.add"
        }),
        "fn(Int, Int) -> Int"
    );
    assert_eq!(
        repl_exec(indoc! {"
            import gleam/list
            :type list.filter_map"
        }),
        "fn(List(a), fn(a) -> Result(b, c)) -> List(b)"
    );
    assert_eq!(
        repl_exec(":type { echo 1 Ok(1) }"),
        "Result(Int, a)", // without the echo side effect
    );
}

#[test]
fn repl_type_cmd_multi() {
    assert_eq!(
        repl_exec(":type 1 False"),
        "Expected exactly one expression."
    );
}

#[test]
fn repl_type_cmd_def() {
    assert_eq!(
        repl_exec(":type const a = 1"),
        "Expected an expression, not a definition."
    );
}

#[test]
fn repl_time_cmd() {
    let (out, _) = run_sgleam_cmd(
        &["repl", "-q"],
        Some(indoc! {"
            :time let x = 10
            x"
        }),
    );
    let lines: Vec<_> = out.lines().collect();
    let [bound, time, read, ..] = lines.as_slice() else {
        panic!("got: {out}");
    };
    assert_eq!(*bound, "10");
    assert!(time.starts_with("Time: "), "got: {out}");
    assert_eq!(*read, "10");
}

#[test]
fn repl_time_cmd_error() {
    let (out, _) = run_sgleam_cmd(&["repl", "-q"], Some(":time panic as \"boom\""));
    assert_eq!(
        out,
        indoc! {"
            Error at <repl>:1
              boom
        "}
    );
}

#[test]
fn repl_time_cmd_multi() {
    let (out, _) = run_sgleam_cmd(&["repl", "-q"], Some(":time 1 + 1 2 + 2"));
    let lines: Vec<_> = out.lines().collect();
    let [first, second, time, ..] = lines.as_slice() else {
        panic!("got: {out}");
    };
    assert_eq!(*first, "2");
    assert_eq!(*second, "4");
    assert!(time.starts_with("Time: "), "got: {out}");
}

#[test]
fn repl_time_cmd_import() {
    assert_eq!(
        repl_exec(":time import gleam/list"),
        "Expected an expression, not a definition."
    );
}

#[test]
fn repl_time_cmd_def() {
    assert_eq!(
        repl_exec(":time const a = 1"),
        "Expected an expression, not a definition."
    );
}

#[test]
fn repl_type_module() {
    assert_eq!(
        repl_exec(indoc! {"
            import gleam/list
            type List {}
            :type list.map"
        }),
        "fn(gleam.List(a), fn(a) -> b) -> gleam.List(b)"
    );
}

#[test]
fn repl_user_module_import() {
    let input = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/inputs/user.gleam");
    assert_eq!(
        run_sgleam_cmd_stdout(
            &["repl", "-q", input],
            Some(&formatdoc! { "
                import gleam/list
                one
                two()
                let _: Three = Num3
                let _: Pair = Pair(1, 2)
                user.two()
                user()
                list(7)
                list.length([1, 2])
                "
            })
        ),
        indoc! {r#"
            1
            2
            Num3
            Pair(1, 2)
            2
            "self"
            7
            2
        "#}
    );
}

/// Where the input ends is the parser's answer, not the reader's guess. A
/// bracket inside a comment opens nothing, and a reader waiting for it to close
/// waits forever, swallowing every line after it.
#[test]
fn repl_reads_to_the_end_of_the_item() {
    assert_eq!(
        repl_exec(indoc! {"
            1 + 1 // {
            5
            6"
        }),
        indoc! {"
            2
            5
            6"
        }
    );
    assert_eq!(
        repl_exec(indoc! {"
            fn f(x) {
              x + 1
            }
            f(1)"
        }),
        "2"
    );
    assert_eq!(
        repl_exec(indoc! {r#"
            import gleam/string
            string.length("a
            b")"#
        }),
        "3"
    );
    assert_eq!(
        repl_exec(indoc! {"
            [1,
            2]"
        }),
        "[1, 2]"
    );
    assert_eq!(
        repl_exec(indoc! {"
            :type case Ok(1) {
              _ -> 2
            }"
        }),
        "Int"
    );
}

#[test]
fn repl_error_in_a_module_that_ran_nothing() {
    assert_eq!(
        repl_exec(&formatdoc! {r#"
            fn f() {{ panic as "boom" }}
            f()"#
        }),
        indoc! {"
            Error at <repl>:1
              boom"
        }
    );
    assert_eq!(
        repl_exec(&formatdoc! {r#"
            fn g() {{
              panic as "old"
            }}
            fn h() {{ g() }}
            h()"#
        }),
        indoc! {"
            Error at <repl>:2
              old"
        }
    );
}

#[test]
fn repl_echo_is_located_in_the_input() {
    assert_eq!(
        repl_exec("echo 42"),
        indoc! {"
            <repl>:1
            42
            42"
        }
    );
    assert_eq!(
        repl_exec(r#"echo 42 as "nota""#),
        indoc! {"
            <repl>:1 nota
            42
            42"
        }
    );
    assert_eq!(
        repl_exec(indoc! {"
            fn g(x) {
              echo x
              echo x * 2
            }
            g(5)"
        }),
        indoc! {"
            <repl>:2
            5
            <repl>:3
            10
            10"
        }
    );
}

#[test]
fn repl_echo_of_an_earlier_input_is_still_located() {
    assert_eq!(
        repl_exec(&formatdoc! {"
            fn g(x) {{
              echo x
            }}
            import gleam/int
            import gleam/float
            g(5)"
        }),
        indoc! {"
            <repl>:2
            5
            5"
        }
    );
    assert_eq!(
        repl_exec(&formatdoc! {"
            let f = fn() {{ echo 7 }}
            import gleam/list
            f()"
        }),
        indoc! {"
            //fn() { ... }
            <repl>:1
            7
            7"
        }
    );
}

#[test]
fn user_module_echo_keeps_the_location() {
    let out = out_in_dir(
        &[(
            "eu.gleam",
            indoc! {r#"
                pub fn main() {
                  echo 42
                  echo 7 as "nota"
                }
            "#},
        )],
        &["eu.gleam"],
        None,
    );

    assert_eq!(
        out,
        indoc! {"
            eu.gleam:2
            42
            eu.gleam:3 nota
            7
        "}
    );
}

/// `sgleam run x.gleam | head` leaves the program printing to a pipe no one
/// reads. The write fails, and a failed print used to panic, which the hook
/// reports as a bug in the gleam compiler for the student to go and file.
#[test]
#[cfg(unix)]
fn a_reader_that_went_away_is_not_a_crash() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    std::fs::write(
        dir.path().join("count.gleam"),
        indoc! {"
            pub fn count(n: Int) -> Nil {
              case n {
                0 -> Nil
                _ -> {
                  echo n
                  count(n - 1)
                }
              }
            }

            pub fn main() {
              count(200000)
            }
        "},
    )
    .expect("write the module");

    let mut child = std::process::Command::new(env!("CARGO_BIN_EXE_sgleam"))
        .current_dir(dir.path())
        .args(["run", "count.gleam"])
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .spawn()
        .expect("run sgleam");
    // The read end goes while the compiler is still working, so every print
    // of the program lands on a closed pipe.
    drop(child.stdout.take());
    let out = child.wait_with_output().expect("wait for sgleam");

    assert_eq!(String::from_utf8_lossy(&out.stderr), "");
}

#[test]
fn repl_runtime_error_is_located_in_the_input() {
    assert_eq!(
        repl_exec(r#"panic as "boom""#),
        indoc! {"
            Error at <repl>:1
              boom"
        }
    );
    assert_eq!(
        repl_exec(indoc! {r#"
            fn f(x) {
              let y = x + 1
              panic as "deep"
            }
            f(1)"#
        }),
        indoc! {"
            Error at <repl>:3
              deep"
        }
    );
    assert_eq!(
        repl_exec("let assert Ok(v) = Error(1)"),
        indoc! {"
            Error at <repl>:1
              Pattern match failed, no pattern matched the value.
              value: Error(1)"
        }
    );
    assert_eq!(
        repl_exec(indoc! {"
            fn f() {
              assert 1 == 2
            }
            f()"
        }),
        indoc! {"
            Error at <repl>:2
              Assertion failed.
              operator: ==
              left: 1
              right: 2"
        }
    );
}

#[test]
fn repl_user_module_error_keeps_the_location() {
    // Native only: the wasm backend loads a file by its base name, so the
    // backends disagree on the very path this test is about.
    let input = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/inputs/user.gleam");
    let out = run_native(
        &["repl", "-q", input],
        Some(&formatdoc! { "
            boom()
            panic as \"here\"
            "
        }),
    )
    .stdout;
    assert_eq!(
        out,
        indoc! {"
            Error at tests/inputs/user.gleam (boom:29)
              boom
            Error at <repl>:1
              here
        "}
    );
}

#[test]
fn repl_user_module_named_like_a_generated_one_keeps_the_location() {
    for name in ["repl0.gleam", "repl1.gleam"] {
        let out = out_in_dir(
            &[(
                name,
                indoc! {r#"
                    pub fn boom() {
                      panic as "boom"
                    }
                "#},
            )],
            &["repl", "-q", name],
            Some(indoc! {"
                fn g() { 7 }
                g()
                boom()
            "}),
        );

        assert_eq!(
            out,
            formatdoc! {"
                7
                Error at {name} (boom:2)
                  boom
            "}
        );
    }
}

#[test]
fn repl_let_of_a_type_from_a_module_out_of_scope() {
    let input = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/inputs/user.gleam");
    let (out, err) = run_sgleam_cmd(
        &["repl", "-q", input],
        Some(indoc! {"
            let x = maybe()
            :type x
            let y = x
            y"
        }),
    );
    assert_eq!(err, "");
    assert_eq!(
        out,
        indoc! {"
            None
            option.Option(Int)
            None
            None
        "}
    );
}

#[test]
fn repl_let_of_a_shadowed_prelude_type() {
    assert_eq!(
        repl_exec(indoc! {"
            type List { L }
            let x = [1]
            :type x
            x
            let y = L
            y"
        }),
        indoc! {"
            [1]
            gleam.List(Int)
            [1]
            L
            L"
        }
    );
}

#[test]
fn repl_let_of_a_type_whose_module_name_the_user_took() {
    assert_eq!(
        repl_exec(indoc! {"
            import gleam/int as gleam
            type List { L }
            let x = [1]
            x
            :type x"
        }),
        indoc! {"
            [1]
            [1]
            gleam.List(Int)"
        }
    );
}

#[test]
fn repl_let_of_two_types_whose_modules_share_a_name() {
    let out = out_in_dir(
        &[(
            "option.gleam",
            indoc! {"
                import gleam/option as opt

                pub type Mine {
                  Mine
                }

                pub fn mine() {
                  Mine
                }

                pub fn maybe() -> opt.Option(Int) {
                  opt.None
                }
            "},
        )],
        &["repl", "-q", "option.gleam"],
        Some(indoc! {"
            let t = #(mine(), maybe())
            t
        "}),
    );

    assert_eq!(
        out,
        indoc! {"
            #(Mine, None)
            #(Mine, None)
        "}
    );
}

#[test]
fn repl_user_module_shadow() {
    let input = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/inputs/user.gleam");
    let (out, err) = run_sgleam_cmd(
        &["repl", "-q", input],
        Some(&formatdoc! { "
            type Three {{ Num0 }}
            let _: Three = Num0
            fn two() {{ 22 }}
            two()
            const one = 11
            one
            "
        }),
    );
    assert_eq!(err, "");
    assert_eq!(
        out,
        indoc! {"
            Num0
            22
            11
        "}
    );
}

#[test]
fn format_stdin() {
    assert_eq!(
        run_sgleam_cmd_stdout(
            &["format"],
            Some(&formatdoc! {r#"
            import gleam / io.{{ debug , }}
            fn main() {{
               debug("Hello world!" )
            }}
            "#}),
        ),
        formatdoc! {r#"
        import gleam/io.{{debug}}

        fn main() {{
          debug("Hello world!")
        }}
        "#}
    )
}

/// Every command that takes a module turns down a directory, `.` included.
#[test]
fn a_directory_where_a_module_is_asked_for() {
    for command in ["run", "check", "test", "repl"] {
        let out = run_in_dir(&[("a.gleam", FORMATTED)], &[command, "."], None);
        let err = String::from_utf8_lossy(&out.stderr);

        assert!(!out.status.success(), "{command}: {err}");
        assert!(err.contains("`.` is a directory"), "{command}: {err}");
    }
}

/// The indentation `format` fixes, and what it turns into.
const UNFORMATTED: &str = indoc! {"
    fn main() {
       1
    }
"};
const FORMATTED: &str = indoc! {"
    fn main() {
      1
    }
"};

fn file_in(dir: &tempfile::TempDir, name: &str) -> String {
    std::fs::read_to_string(dir.path().join(name)).expect("read the formatted file")
}

#[test]
fn format_writes_the_file() {
    let (dir, out) = run_in_new_dir(&[("a.gleam", UNFORMATTED)], &["format", "a.gleam"], None);

    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(file_in(&dir, "a.gleam"), FORMATTED);
}

#[test]
fn format_check_names_the_file_and_leaves_it_alone() {
    let (dir, out) = run_in_new_dir(
        &[("a.gleam", UNFORMATTED)],
        &["format", "--check", "a.gleam"],
        None,
    );

    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("a.gleam"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(file_in(&dir, "a.gleam"), UNFORMATTED);
}

#[test]
fn format_check_passes_on_a_formatted_file() {
    let (_dir, out) = run_in_new_dir(
        &[("a.gleam", FORMATTED)],
        &["format", "--check", "a.gleam"],
        None,
    );

    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
}

/// A directory stands for every `.gleam` file under it.
#[test]
fn format_reaches_the_files_under_a_directory() {
    let (dir, out) = run_in_new_dir(
        &[("a.gleam", UNFORMATTED), ("sub/b.gleam", UNFORMATTED)],
        &["format", "."],
        None,
    );

    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(file_in(&dir, "a.gleam"), FORMATTED);
    assert_eq!(file_in(&dir, "sub/b.gleam"), FORMATTED);
}

#[test]
fn format_check_fails_over_a_directory() {
    let (dir, out) = run_in_new_dir(
        &[("sub/b.gleam", UNFORMATTED)],
        &["format", "--check", "sub"],
        None,
    );

    assert!(!out.status.success());
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("b.gleam"),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(file_in(&dir, "sub/b.gleam"), UNFORMATTED);
}

/// A path that leaves the current directory, which `run` turns down and
/// `format` takes.
#[test]
fn format_a_file_outside_the_current_directory() {
    let (dir, _) = run_in_new_dir(&[("a.gleam", UNFORMATTED), ("sub/b.gleam", "")], &[], None);
    let out = sgleam()
        .current_dir(dir.path().join("sub"))
        .args(["format", "../a.gleam"])
        .output()
        .expect("run sgleam");

    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );
    assert_eq!(file_in(&dir, "a.gleam"), FORMATTED);
}

#[test]
fn repl_welcome_message() {
    assert_eq!(run_sgleam_cmd_stdout(&[], None), welcome_message())
}

fn repl_exec(s: &str) -> String {
    run_sgleam_cmd_stdout(&["repl", "-q"], Some(s))
        .strip_suffix('\n')
        .unwrap_or("")
        .into()
}

// `smain(String)` / `smain(List(String))` entry points require `run_main`'s
// dispatch based on the detected smain signature. The WASM wrapper only calls
// `main()`, so these stay native-only.
#[test]
fn smain_list_string() {
    let input = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/inputs/smain_list_string.gleam"
    );
    let (out, err) = run_sgleam_cmd_native_only(
        &["run", input],
        Some(&formatdoc! {
            "
            An example
            with
            three lines"
        }),
    );
    assert_snapshot!(formatdoc! {"
        STDOUT
        {out}
        STDERR
        {err}"
    });
}

// The String an smain returns is printed as it is, not as Gleam would write
// it: the newline inside it is a line break, and no quotes surround it.
#[test]
fn smain_prints_its_string_as_it_is() {
    let input = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/inputs/smain_lines.gleam"
    );
    let (out, err) = run_sgleam_cmd(&["run", input], None);
    assert_eq!((out.as_str(), err.as_str()), ("a\nb\n", ""));
}

// The type smain declares, not the value it gives back, decides how the run
// prints it. A `Dynamic` prints as `string.inspect` writes it.
#[test]
fn smain_prints_a_dynamic_by_its_type() {
    for (value, expected) in [
        ("dynamic.string(\"a\")", "\"a\"\n"),
        ("dynamic.nil()", "Nil\n"),
    ] {
        let source = format!("import gleam/dynamic\n\npub fn smain() {{\n  {value}\n}}\n");
        let out = out_in_dir(&[("d.gleam", &source)], &["run", "d.gleam"], None);
        assert_eq!(out, expected, "{value}");
    }
}

// A list of printable codes prints as the list, and not as the charlist that
// gleam writes.
#[test]
fn a_list_of_printable_codes_is_not_a_charlist() {
    let source = indoc! {r#"
        import gleam/string

        pub type Box {
          Box(codes: List(Int))
        }

        pub fn smain() {
          let codes = [70, 85, 90]
          echo [codes]
          #(Box(codes), string.inspect(codes))
        }
    "#};
    let expected = indoc! {r#"
        d.gleam:9
        [[70, 85, 90]]
        #(Box(codes: [70, 85, 90]), "[70, 85, 90]")
    "#};
    let out = out_in_dir(&[("d.gleam", source)], &["run", "d.gleam"], None);
    assert_eq!(out, expected);
    assert_eq!(repl_exec("[70, 85, 90]"), "[70, 85, 90]");
}

// JavaScript reserves these names, which the user does not know.
#[test]
fn a_label_prints_as_the_user_wrote_it() {
    let source = indoc! {"
        pub type T {
          T(constructor: Int, then: Int, prototype: Int)
        }

        pub fn smain() {
          echo T(1, 2, 3)
        }
    "};
    let expected = indoc! {"
        d.gleam:6
        T(constructor: 1, then: 2, prototype: 3)
        T(constructor: 1, then: 2, prototype: 3)
    "};
    let out = out_in_dir(&[("d.gleam", source)], &["run", "d.gleam"], None);
    assert_eq!(out, expected);
}

// Only a function runs as examples, even when a constant holds one.
#[test]
fn a_constant_named_as_examples_does_not_run() {
    let source = indoc! {"
        import sgleam/check

        pub const a_examples = 1

        pub const b_examples = c_examples

        pub fn c_examples() {
          check.eq(1 + 1, 2)
        }
    "};
    let expected = indoc! {"
        Running tests...
          d.gleam/c_examples
        1 test, 1 success, 0 failures and 0 errors.
    "};
    let out = out_in_dir(
        &[("d.gleam", source)],
        &["test", "--no-coverage", "d.gleam"],
        None,
    );
    assert_eq!(out, expected);
}

// The output of this module has the name of the JavaScript prelude.
#[test]
fn a_module_named_prelude_runs() {
    let source = indoc! {"
        pub type T {
          T(Int)
        }

        pub fn smain() {
          same(T(1), T(1))
        }

        fn same(a: T, b: T) -> Bool {
          a == b
        }
    "};
    let out = out_in_dir(
        &[("prelude.gleam", source)],
        &["run", "prelude.gleam"],
        None,
    );
    assert_eq!(out, "True\n");
}

#[test]
fn smain_string() {
    let input = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/inputs/smain_string.gleam"
    );
    let (out, err) = run_sgleam_cmd_native_only(
        &["run", input],
        Some(indoc! {"
            hello
            world"
        }),
    );
    assert_snapshot!(formatdoc! {"
        STDOUT
        {out}
        STDERR
        {err}"
    });
}

#[test]
fn args_without_env() {
    for (name, entry) in [
        ("main_empty", "main"),
        ("smain", "smain"),
        ("smain_string", "smain"),
        ("smain_list_string", "smain"),
    ] {
        let input = format!("{}/tests/inputs/{name}.gleam", env!("CARGO_MANIFEST_DIR"));
        let (out, err) = run_sgleam_cmd_native_only(&["run", &input, "easy"], Some("x"));
        assert_eq!(out, "", "{name}");
        assert!(
            err.contains(&format!("{entry} does not take arguments")),
            "{name}: {err}"
        );
    }
}

#[test]
fn smain_env_receives_the_args() {
    let input = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/inputs/smain_env.gleam");
    let (out, err) = run_sgleam_cmd_native_only(&["run", input, "easy", "2"], None);
    assert!(out.starts_with(r#"#(["easy", "2"], True,"#), "{out}{err}");
}

#[test]
fn smain_type_alias() {
    let input = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/inputs/smain_alias.gleam"
    );
    let (out, _err) = run_sgleam_cmd_native_only(&["run", input], Some("hello"));
    assert_eq!(out.trim(), "hello");
}

#[test]
fn run_bit_array() {
    let input = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/inputs/bit_array.gleam");
    let expected = formatdoc! {"
        <<1, 2>>
        <<1, 44>>
        <<1, 44>>
        <<63, 192, 0, 0>>
        <<0, 104, 0, 105>>
        7
        258
        -1
        258
        <<20, 30>>
        <<9, 9>>
        3
        42"
    };
    assert_eq!(
        run_sgleam_cmd_native_only(&["run", input], None).0.trim(),
        expected
    );
}

fn run_sgleam_cmd_stdout(args: &[&str], input: Option<&str>) -> String {
    run_sgleam_cmd(args, input).0
}

/// What sgleam says about a module that does not compile, with `env` set.
/// The module names an unknown variable, so the answer carries a span, which
/// is what write_span() and codespan_reporting colour.
fn stderr_of_a_broken_module(env: &[(&str, &str)]) -> Vec<u8> {
    let dir = tempfile::tempdir().expect("a temporary directory");
    std::fs::write(
        dir.path().join("broken.gleam"),
        "pub fn main() { unknown_variable }\n",
    )
    .expect("write the module");

    let mut cmd = sgleam();
    cmd.current_dir(dir.path())
        .env_remove("NO_COLOR")
        .args(["run", "broken.gleam"]);
    for (name, value) in env {
        cmd.env(name, value);
    }
    cmd.output().expect("run sgleam").stderr
}

#[test]
fn error_output_has_ansi_colors() {
    let err = stderr_of_a_broken_module(&[("FORCE_COLOR", "1")]);
    assert!(
        err.contains(&0x1b),
        "expected ANSI escape codes in stderr, got: {:?}",
        String::from_utf8_lossy(&err)
    );
}

#[test]
fn no_color_keeps_the_codes_out_of_a_diagnostic() {
    let err = stderr_of_a_broken_module(&[("FORCE_COLOR", "1"), ("NO_COLOR", "1")]);
    let text = String::from_utf8_lossy(&err);
    assert!(
        !err.contains(&0x1b),
        "expected no escape codes, got: {text}"
    );
    assert!(
        text.contains("Unknown variable"),
        "expected the diagnostic, got: {text}"
    );
}

#[test]
fn an_empty_no_color_asks_for_nothing() {
    let err = stderr_of_a_broken_module(&[("FORCE_COLOR", "1"), ("NO_COLOR", "")]);
    assert!(
        err.contains(&0x1b),
        "expected ANSI escape codes in stderr, got: {:?}",
        String::from_utf8_lossy(&err)
    );
}

#[test]
fn examples_compile() {
    let project_root = std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/.."))
        .canonicalize()
        .expect("canonicalize project root");
    let examples_dir = project_root.join("examples");
    let mut checked = 0;
    for entry in std::fs::read_dir(&examples_dir).expect("read examples dir") {
        let path = entry.expect("read entry").path();
        if path.extension().and_then(|e| e.to_str()) == Some("gleam") {
            let output = sgleam()
                .current_dir(&project_root)
                .args(["check", path.to_str().expect("a utf8 path")])
                .output()
                .expect("run sgleam check");
            let err = String::from_utf8_lossy(&output.stderr);
            assert!(
                output.status.success() && !err.contains("error:"),
                "example {} failed to compile:\n{err}",
                path.display()
            );
            checked += 1;
        }
    }
    assert!(checked > 0, "no example in {examples_dir:?}");
}

/// The other tests that compare the two builds are repl sessions. Listing the
/// file is the whole test — `run_sgleam_cmd` runs both backends and asserts
/// they agree.
///
/// The paths are relative to the crate directory, which is the cwd of both:
/// neither `run_native` nor `run_wasm` sets one.
#[cfg(feature = "wasm-backend")]
#[test]
fn test_output_agrees_between_backends() {
    for file in [
        "tests/inputs/check_eq.gleam",
        "tests/inputs/check_approx.gleam",
        "tests/inputs/check_true_false.gleam",
        "tests/inputs/check_progress.gleam",
        "tests/inputs/check_todo_panic_stackoverflow.gleam",
        // The ones above fail, and the exit code of a run that passes is 0.
        "tests/inputs/check_all_pass.gleam",
    ] {
        // The wrapper of the wasm has no report of the coverage.
        run_sgleam_cmd(&["test", "--no-coverage", file], None);
    }
}

/// A REPL whose file does not compile exits with 1, where an input that
/// fails leaves the exit code at 0.
#[cfg(feature = "wasm-backend")]
#[test]
fn repl_of_a_file_that_does_not_compile_agrees_between_backends() {
    let (_, err) = run_sgleam_cmd(
        &["repl", "-q", "tests/inputs/import_unknown.gleam"],
        Some("1"),
    );
    assert!(err.contains("error: Unknown module"), "got: {err}");
}

#[cfg(feature = "wasm-backend")]
#[test]
fn check_output_agrees_between_backends() {
    // `check_eq.gleam` has a failing example, which `check` does not run.
    // Not `Invalid.gleam`, whose whole diagnostic is about a file name the
    // wasm library is never given, nor `gleam.gleam`.
    for file in [
        "tests/inputs/check_eq.gleam",
        "tests/inputs/hello_world.gleam",
        "tests/inputs/import_unknown.gleam",
        "tests/inputs/main_todo.gleam",
        "tests/inputs/unused_import.gleam",
    ] {
        run_sgleam_cmd(&["check", file], None);
    }
}

#[test]
fn check_location_is_relative_to_the_test() {
    let out = out_in_dir(
        &[
            (
                "helper.gleam",
                indoc! {"
                    pub fn boom() -> Int {
                      panic as \"boom\"
                    }
                "},
            ),
            (
                "t.gleam",
                indoc! {"
                    import helper
                    import sgleam/check

                    pub fn boom_examples() {
                      check.eq(helper.boom(), 1)
                      check.eq(1 + 1, 3)
                    }
                "},
            ),
        ],
        &["test", "t.gleam"],
        None,
    );

    assert!(out.contains("  t.gleam/boom_examples\n"), "got: {out}");
    assert!(out.contains("Error at helper.gleam (boom:2)"), "got: {out}");
    assert!(out.contains("Failure at line 6"), "got: {out}");
}

/// What every other test runner says in its exit code, and all a CI job has
/// of the run to read.
#[test]
fn failing_tests_exit_with_nonzero() {
    let input = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/inputs/check_eq.gleam");
    let output = sgleam().args(["test", input]).output().expect("run sgleam");
    assert!(
        !output.status.success(),
        "expected non-zero exit code for a failed check"
    );
}

#[test]
fn passing_tests_exit_with_zero() {
    let status = run_in_dir(
        &[(
            "ok.gleam",
            indoc! {"
                import sgleam/check

                pub fn add_examples() {
                  check.eq(1 + 1, 2)
                }
            "},
        )],
        &["test", "ok.gleam"],
        None,
    )
    .status;

    assert!(status.success(), "expected a zero exit code, got: {status}");
}

#[test]
fn test_runs_the_examples_of_every_file() {
    let out = out_in_dir(
        &[
            (
                "a.gleam",
                indoc! {"
                    import sgleam/check

                    pub fn a_examples() {
                      check.eq(1 + 1, 2)
                    }
                "},
            ),
            (
                "b.gleam",
                indoc! {"
                    import sgleam/check

                    pub fn b_examples() {
                      check.eq(2 + 2, 4)
                    }
                "},
            ),
        ],
        &["test", "a.gleam", "b.gleam"],
        None,
    );

    assert!(out.contains("  a.gleam/a_examples\n"), "got: {out}");
    assert!(out.contains("  b.gleam/b_examples\n"), "got: {out}");
    assert!(out.contains("2 tests, 2 successes"), "got: {out}");
}

#[test]
fn test_of_a_file_given_twice_runs_it_once() {
    let out = out_in_dir(
        &[(
            "a.gleam",
            indoc! {"
                import sgleam/check

                pub fn a_examples() {
                  check.eq(1 + 1, 2)
                }
            "},
        )],
        &["test", "a.gleam", "./a.gleam"],
        None,
    );

    assert!(out.contains("1 test, 1 success"), "got: {out}");
    assert!(
        out.contains("Every part of the code ran in some example."),
        "got: {out}"
    );
}

/// The build skips a file whose path is not a module name, so a test run
/// of it would pass with no example run.
#[test]
fn test_of_a_file_that_is_not_a_module_fails() {
    let output = run_in_dir(
        &[(
            "dir-1/ok.gleam",
            indoc! {"
                import sgleam/check

                pub fn add_examples() {
                  check.eq(1 + 1, 2)
                }
            "},
        )],
        &["test", "dir-1/ok.gleam"],
        None,
    );
    let err = String::from_utf8_lossy(&output.stderr);

    assert!(!output.status.success(), "expected a nonzero exit code");
    assert!(err.contains("not a module"), "got: {err}");
}

/// Two files with one name in different directories, one with no example, one
/// given twice, and one that is only imported, whose examples do not run.
#[test]
fn test_runs_many_files() {
    let files = [
        (
            "a.gleam",
            indoc! {"
                import helper
                import sgleam/check

                pub fn b_examples() {
                  check.eq(helper.boom(), 1)
                  check.eq(1, 1)
                }

                pub fn a_examples() {
                  helper.half(1)
                }
            "},
        ),
        (
            "helper.gleam",
            indoc! {"
                import sgleam/check

                pub fn boom() -> Int {
                  panic as \"boom\"
                }

                pub fn half(n: Int) -> Bool {
                  check.eq(n / 2, 1)
                }

                pub fn helper_examples() {
                  check.eq(1, 2)
                }
            "},
        ),
        (
            "dir/a.gleam",
            "import sgleam/check\n\npub fn a_examples() {\n  check.true(True)\n}\n",
        ),
        ("none.gleam", "pub fn f() {\n  1\n}\n"),
    ];
    let given = ["none.gleam", "a.gleam", "dir/a.gleam", "./a.gleam"];
    let run = |args: &[&str]| {
        let args = [args, &["-d", "none"], &given].concat();
        let output = run_in_dir(&files, &args, None);
        assert_eq!(output.status.code(), Some(1), "{args:?}");
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    let plain = run(&["test", "--no-coverage"]);
    let covered = run(&["test"]);
    assert!(covered.starts_with(&plain), "{covered}");
    assert!(
        plain.contains("4 tests, 2 successes, 1 failure and 1 error."),
        "{plain}"
    );
    assert!(!plain.contains("helper_examples"), "{plain}");
}

/// `sign.gleam` has no marks, and uses a constant with a check of a file whose
/// marks move it.
#[test]
fn test_marks_a_file_with_a_check_in_a_constant() {
    let out = out_in_dir(
        &[
            (
                "words.gleam",
                indoc! {"
                    import sgleam/check

                    pub fn zero() {
                      \"zero\"
                    }

                    pub const same = check.eq
                "},
            ),
            (
                "sign.gleam",
                "import words\n\npub fn check_one() {\n  words.same(1, 1)\n}\n",
            ),
            (
                "top.gleam",
                "import sign\n\npub fn top_examples() {\n  sign.check_one()\n}\n",
            ),
        ],
        &["test", "top.gleam", "words.gleam"],
        None,
    );
    assert!(out.contains("1 test, 1 success"), "{out}");
    assert!(out.contains("words.gleam:3"), "{out}");
}

#[test]
fn test_refuses_one_file_that_is_not_a_module() {
    let source = "pub fn a_examples() {\n  assert True\n}\n";
    let output = run_in_dir(
        &[("ok.gleam", source), ("dir-1/bad.gleam", source)],
        &["test", "ok.gleam", "dir-1/bad.gleam"],
        None,
    );
    let err = String::from_utf8_lossy(&output.stderr);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
    assert!(err.contains("bad.gleam"), "{err}");
    assert!(err.contains("not a module"), "{err}");
}

#[test]
fn runtime_error_exits_with_nonzero() {
    let input = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/inputs/runtime_panic.gleam"
    );
    let output = sgleam().args(["run", input]).output().expect("run sgleam");
    assert!(
        !output.status.success(),
        "expected non-zero exit code for runtime error"
    );
}

// The repl exits 0 after an error of smain, so only the output shows that the
// world ran.
#[test]
fn world_in_repl() {
    let root = std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/.."));
    sgleam()
        .current_dir(&root)
        .args(["repl", "-q", "-d", "none", "cli/tests/images/world1.gleam"])
        .write_stdin("smain()\n")
        .assert()
        .success()
        .stderr("")
        .stdout("Image\n");
}

#[test]
fn world_in_repl_let_binds_without_running() {
    let (stdout, stderr) = run_sgleam_cmd(
        &["repl", "-q", "-d", "none"],
        Some(indoc! {"
            import sgleam/fill
            import sgleam/image
            import sgleam/world
            let w = world.create(0, fn(_) { image.circle(1, fill.red) }) |> world.stop_when(fn(_) { echo True })
            let a = world.animation(fn(_) { image.circle(1, fill.red) })
        "}),
    );
    assert_eq!(stdout, "//world\n//animation\n");
    assert!(!stderr.contains("True"), "{stderr}");
}

#[test]
fn check_failure_prints_the_images() {
    let root = std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/.."));
    let out = sgleam()
        .current_dir(&root)
        .args(["test", "-d", "blocks", "cli/tests/inputs/check_same.gleam"])
        .output()
        .expect("sgleam runs");
    let stdout = String::from_utf8_lossy(&out.stdout);
    assert!(stdout.contains("Actual  :\n\x1b[38;2;255;0;0"), "{stdout}");
    assert!(stdout.contains("Expected:\n\x1b[38;2;0;0;255"), "{stdout}");
    assert!(!stdout.contains("Path("), "{stdout}");
}

// The output of a test is a pipe, which shows no graphics of Kitty.
#[test]
fn kitty_display_fails_where_the_terminal_does_not_support_it() {
    let root = std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/.."));
    let out = sgleam()
        .current_dir(&root)
        .args(["run", "-d", "kitty", "cli/tests/inputs/bit_array.gleam"])
        .output()
        .expect("sgleam runs");
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    assert!(
        stderr.contains("does not support the `kitty` display"),
        "{stderr}"
    );
}

#[test]
fn mworld_draws_the_players_of_the_players_flag() {
    let source = indoc! {"
        import sgleam/fill
        import sgleam/image
        import sgleam/mworld

        pub fn smain() {
          mworld.create(0, min: 1, max: 4, to_image: fn(_, player) {
            echo mworld.player_index(player)
            image.square(10, fill.red)
          })
          |> mworld.on_tick(fn(n) { n + 1 })
          |> mworld.stop_when(fn(n) { n >= 1 })
        }
    "};
    let out = out_in_dir(
        &[("game.gleam", source)],
        &["run", "-d", "none", "--players", "3", "game.gleam"],
        None,
    );
    let players: std::collections::BTreeSet<&str> = out
        .lines()
        .filter(|line| !line.starts_with("game.gleam") && *line != "Image")
        .collect();
    assert_eq!(players, ["1", "2", "3"].into(), "{out}");
}

// The display decides how many frames a world at 100 Hz shows, so the test
// looks only at the time of the ticks.
#[test]
fn world_clamps_the_tick_rate_to_100() {
    let source = indoc! {"
        import sgleam/image
        import sgleam/stroke
        import sgleam/internal/system
        import sgleam/world

        pub fn smain() {
          world.create(#(0, system.unix_time_ms()), fn(_) { image.circle(20, stroke.red) })
          |> world.tick_rate(1000)
          |> world.on_tick(fn(state) {
            let #(ticks, start) = state
            case ticks + 1 == 5 {
              True -> {
                echo system.unix_time_ms() - start >= 40 as \"max\"
                Nil
              }
              False -> Nil
            }
            #(ticks + 1, start)
          })
          |> world.stop_when(fn(state) { state.0 == 5 })
        }
    "};
    let out = out_in_dir(
        &[("game.gleam", source)],
        &["run", "-d", "none", "game.gleam"],
        None,
    );
    assert!(out.contains("max\nTrue\n"), "{out}");
}

/// Each tick takes longer than the time between two of them, as on a machine
/// that is late, and the stepped clock still shows a view for each.
#[test]
fn a_late_world_shows_each_tick_with_the_stepped_clock() {
    let source = indoc! {"
        import sgleam/fill
        import sgleam/image
        import sgleam/internal/system
        import sgleam/world

        fn wait(until: Int) -> Nil {
          case system.unix_time_ms() >= until {
            True -> Nil
            False -> wait(until)
          }
        }

        pub fn smain() {
          world.create(0, fn(_) { image.square(10, fill.red) })
          |> world.tick_rate(50)
          |> world.on_tick(fn(ticks) {
            wait(system.unix_time_ms() + 60)
            echo ticks + 1 as \"tick\"
          })
          |> world.stop_when(fn(ticks) { ticks == 4 })
        }
    "};
    let dir = tempfile::tempdir().expect("a temporary directory");
    std::fs::write(dir.path().join("game.gleam"), source).expect("write the module");
    let output = sgleam()
        .current_dir(dir.path())
        .env("SGLEAM_STEPPED_CLOCK", "1")
        .args(["run", "-d", "none", "game.gleam"])
        .output()
        .expect("run sgleam");
    let out = String::from_utf8_lossy(&output.stdout);
    let shown: Vec<&str> = out.lines().filter(|line| !line.contains("tick")).collect();
    assert_eq!(
        shown,
        [
            "Image", "1", "Image", "2", "Image", "3", "Image", "4", "Image"
        ],
        "{out}{}",
        String::from_utf8_lossy(&output.stderr)
    );
}

/// A terminal backend that `-d` names prints even when stdout is not a
/// terminal, so the image itself goes out, and not the word `Image`.
#[test]
fn an_image_that_smain_returns_goes_to_the_terminal() {
    let source = indoc! {"
        import sgleam/fill
        import sgleam/image

        pub fn smain() {
          image.square(4, fill.red)
        }
    "};
    let args = ["run", "-d", "blocks", "app.gleam"];
    let out = out_in_dir(&[("app.gleam", source)], &args, None);
    assert!(out.contains("\u{1b}["), "{out}");
}

#[test]
fn animation_fails_with_the_players_flag() {
    let source = indoc! {"
        import sgleam/fill
        import sgleam/image
        import sgleam/world

        pub fn smain() {
          world.animation(fn(t) { image.square(10 + t % 3, fill.red) })
        }
    "};
    let out = run_in_dir(
        &[("anim.gleam", source)],
        &["run", "-d", "none", "--players", "1", "anim.gleam"],
        None,
    );
    assert!(!out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "Error: an animation takes no players, and --players asks for 1\n"
    );
}

#[test]
fn world_fails_with_players_outside_its_range() {
    let source = indoc! {"
        import sgleam/fill
        import sgleam/image
        import sgleam/world

        pub fn smain() {
          world.create(0, fn(n) { image.square(10 + n, fill.red) })
          |> world.on_tick(fn(n) { n + 1 })
          |> world.stop_when(fn(n) { n >= 1 })
        }
    "};
    let out = run_in_dir(
        &[("game.gleam", source)],
        &["run", "-d", "none", "--players", "2", "game.gleam"],
        None,
    );
    assert!(!out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "Error: the game takes from 1 to 1 players, and 2 play here\n"
    );
}

/// Linux finds a graphical display only through these variables, so a test
/// without them sees what a terminal over ssh sees.
#[test]
#[cfg(target_os = "linux")]
fn mworld_of_several_players_fails_with_no_display() {
    let source = indoc! {"
        import sgleam/fill
        import sgleam/image
        import sgleam/mworld

        pub fn smain() {
          mworld.create(0, min: 2, max: 2, to_image: fn(_, _) {
            image.square(10, fill.red)
          })
        }
    "};
    let out = run_without_display("game.gleam", source, &["run", "game.gleam"]);
    assert!(!out.status.success());
    assert_eq!(
        String::from_utf8_lossy(&out.stdout),
        "Error: the game takes at least 2 players, and the terminal shows one, so they need a window each\n"
    );
}

/// `-d window` does not fall back to the terminal, so sgleam checks for a
/// window before the program runs, as it does for `-d kitty`.
#[test]
#[cfg(target_os = "linux")]
fn run_with_a_window_and_no_display_says_how_to_use_the_terminal() {
    let out = run_without_display(
        "hello.gleam",
        "pub fn main() { Nil }",
        &["run", "-d", "window", "hello.gleam"],
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(out.stdout.is_empty());
    assert!(
        stderr.contains("This session has no graphical display.")
            && stderr.contains("Leave out `-d window` to show the images in the terminal"),
        "{stderr}"
    );
}

/// The terminal shows one player only, so several players with `-d window`
/// get no hint about the terminal.
#[test]
#[cfg(target_os = "linux")]
fn run_with_several_players_and_no_display_says_that_each_needs_a_window() {
    let out = run_without_display(
        "hello.gleam",
        "pub fn main() { Nil }",
        &["run", "--players", "2", "-d", "window", "hello.gleam"],
    );
    let stderr = String::from_utf8_lossy(&out.stderr);
    assert!(!out.status.success());
    assert!(
        stderr.contains("Each player needs a window") && !stderr.contains("terminal"),
        "{stderr}"
    );
}

/// The binary run on `name` in a fresh directory, with none of the
/// variables that name a graphical display.
#[cfg(target_os = "linux")]
fn run_without_display(name: &str, source: &str, args: &[&str]) -> std::process::Output {
    let dir = tempfile::tempdir().expect("a temporary directory");
    std::fs::write(dir.path().join(name), source).expect("write the module");
    sgleam()
        .current_dir(dir.path())
        .env_remove("DISPLAY")
        .env_remove("WAYLAND_DISPLAY")
        .env_remove("WAYLAND_SOCKET")
        .args(args)
        .output()
        .expect("run sgleam")
}

/// A project of its own: the files written into a fresh directory, and the
/// binary run there. A test that needs a module of the user's needs somewhere
/// to put it, which is most of what writing one takes.
fn run_in_dir(files: &[(&str, &str)], args: &[&str], input: Option<&str>) -> std::process::Output {
    run_in_new_dir(files, args, input).1
}

/// The binary run in `dir`.
fn run_in(dir: &std::path::Path, args: &[&str], input: Option<&str>) -> std::process::Output {
    let mut cmd = sgleam();
    cmd.current_dir(dir).args(args);
    if let Some(input) = input {
        cmd.write_stdin(input.to_string());
    }
    cmd.output().expect("run sgleam")
}

/// `run_in_dir`, with the directory handed back, for a test that reads what
/// the run wrote in it.
fn run_in_new_dir(
    files: &[(&str, &str)],
    args: &[&str],
    input: Option<&str>,
) -> (tempfile::TempDir, std::process::Output) {
    let dir = tempfile::tempdir().expect("a temporary directory");
    for (name, source) in files {
        let path = dir.path().join(name);
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create the directory");
        }
        std::fs::write(path, source).expect("write the module");
    }
    let output = run_in(dir.path(), args, input);
    (dir, output)
}

/// What `run_in_dir` printed.
fn out_in_dir(files: &[(&str, &str)], args: &[&str], input: Option<&str>) -> String {
    String::from_utf8_lossy(&run_in_dir(files, args, input).stdout).into_owned()
}

/// What a backend printed on stdout and stderr, with the paths and the ends
/// of line of every platform alike, and the code it exited with.
struct Ran {
    stdout: String,
    stderr: String,
    #[cfg(feature = "wasm-backend")]
    code: Option<i32>,
}

impl Ran {
    fn new(output: &std::process::Output) -> Ran {
        let text = |bytes: &[u8]| {
            String::from_utf8_lossy(bytes)
                .replace('\\', "/")
                .replace("\r\n", "\n")
        };
        Ran {
            stdout: text(&output.stdout),
            stderr: text(&output.stderr),
            #[cfg(feature = "wasm-backend")]
            code: output.status.code(),
        }
    }
}

fn run_native(args: &[&str], input: Option<&str>) -> Ran {
    let mut cmd = sgleam();
    cmd.args(args);
    if let Some(input) = input {
        cmd.write_stdin(format!("{input}\n"));
    }
    Ran::new(&cmd.output().expect("run sgleam"))
}

#[cfg(feature = "wasm-backend")]
fn run_wasm(args: &[&str], input: Option<&str>) -> Ran {
    let project_root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .canonicalize()
        .expect("canonicalize project root");
    let sgleam_ts = project_root.join("wasm/sgleam.ts");
    let mut cmd = std::process::Command::new("deno");
    cmd.args([
        "run",
        "--quiet",
        "--config",
        project_root
            .join("wasm/tests/deno.json")
            .to_str()
            .expect("utf8"),
        "--allow-read",
        sgleam_ts.to_str().expect("utf8"),
    ]);
    cmd.args(args);
    cmd.stdin(std::process::Stdio::piped());
    cmd.stdout(std::process::Stdio::piped());
    cmd.stderr(std::process::Stdio::piped());
    let mut child = cmd.spawn().expect("spawn deno");
    if let Some(input) = input {
        use std::io::Write;
        let stdin = child.stdin.as_mut().expect("stdin");
        stdin
            .write_all(format!("{input}\n").as_bytes())
            .expect("write stdin");
    }
    Ran::new(&child.wait_with_output().expect("wait deno"))
}

/// Runs the binary, and checks that the browser build prints the same when the
/// feature `wasm-backend` is on.
fn run_sgleam_cmd(args: &[&str], input: Option<&str>) -> (String, String) {
    let native = run_native(args, input);
    #[cfg(feature = "wasm-backend")]
    {
        let wasm = run_wasm(args, input);
        // Random per-run suffixes (`repl_main_XXXXXXXX`, etc.) and warning
        // line numbers depending on HashMap iteration order would cause
        // spurious diffs between backends.
        let normalize = |s: &str| {
            let s = normalize_user_module(&strip_repl_suffix(s), args);
            normalize_durations(&normalize_warning_locations(&s))
        };
        assert_same_run(
            &native,
            &wasm,
            normalize,
            &format!("the browser build, {args:?}"),
        );
    }
    (native.stdout, native.stderr)
}

/// Checks that `other`, a run of `what`, printed what `native` did and exited
/// with the same code. `normalize` takes out what differs between two runs.
#[cfg(feature = "wasm-backend")]
fn assert_same_run(native: &Ran, other: &Ran, normalize: impl Fn(&str) -> String, what: &str) {
    for (stream, native, other) in [
        ("stdout", &native.stdout, &other.stdout),
        ("stderr", &native.stderr, &other.stderr),
    ] {
        assert_eq!(normalize(native), normalize(other), "{stream} of {what}");
    }
    assert_eq!(native.code, other.code, "exit code of {what}");
}

/// The wasm library is given source and not a path, so everything it compiles
/// is `user.gleam`. The name of the file is the one thing the two backends
/// cannot be made to agree on without changing what the library is asked for.
#[cfg(feature = "wasm-backend")]
fn normalize_user_module(s: &str, args: &[&str]) -> String {
    let mut s = s.to_string();
    for arg in args {
        if arg.ends_with(".gleam") {
            s = s.replace(arg, "user.gleam");
        }
    }
    s
}

#[cfg(feature = "wasm-backend")]
fn normalize_warning_locations(s: &str) -> String {
    let mut result = String::with_capacity(s.len());
    let mut chars = s.chars().peekable();
    while let Some(c) = chars.next() {
        result.push(c);
        // Detect pattern like ".gleam:NN:MM" and replace numbers
        if result.ends_with(".gleam:") {
            // consume and replace digits
            while matches!(chars.peek(), Some(ch) if ch.is_ascii_digit()) {
                chars.next();
            }
            result.push('N');
            if chars.peek() == Some(&':') {
                chars.next();
                result.push(':');
                while matches!(chars.peek(), Some(ch) if ch.is_ascii_digit()) {
                    chars.next();
                }
                result.push('N');
            }
        }
    }
    // Also normalize "┌─ /src/... :NN:MM" already handled by .gleam prefix.
    // Normalize leading line-number gutter in error/warning diagnostics:
    //   "42 │ ..." → "NN │ ..."  (these differ because of non-deterministic
    //   HashMap ordering that shifts code up/down a few lines)
    let mut lines: Vec<String> = Vec::new();
    for line in result.lines() {
        let trimmed = line.trim_start();
        let indent_len = line.len() - trimmed.len();
        if let Some(rest) = trimmed.strip_prefix(|c: char| c.is_ascii_digit()) {
            let rest_trimmed = rest.trim_start_matches(|c: char| c.is_ascii_digit());
            if rest_trimmed.starts_with(" │") || rest_trimmed.starts_with(" \u{2502}") {
                let mut out = String::new();
                out.push_str(&line[..indent_len]);
                out.push_str("NN");
                out.push_str(rest_trimmed);
                lines.push(out);
                continue;
            }
        }
        lines.push(line.to_string());
    }
    let mut joined = lines.join("\n");
    if result.ends_with('\n') {
        joined.push('\n');
    }
    joined
}

/// `:time` reports a measurement, which no two runs agree on.
#[cfg(feature = "wasm-backend")]
fn normalize_durations(s: &str) -> String {
    let mut result = String::with_capacity(s.len());
    for line in s.split_inclusive('\n') {
        if line.starts_with("Time: ") {
            result.push_str("Time: N");
            if line.ends_with('\n') {
                result.push('\n');
            }
        } else {
            result.push_str(line);
        }
    }
    result
}

fn run_sgleam_cmd_native_only(args: &[&str], input: Option<&str>) -> (String, String) {
    let ran = run_native(args, input);
    (ran.stdout, ran.stderr)
}

#[test]
fn help_names_the_program_in_its_usage() {
    let output = sgleam().arg("help").output().expect("run sgleam");
    let out = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "got: {out}");
    assert!(out.contains("Usage: sgleam "), "got: {out}");
}

#[test]
fn help_shows_the_help_of_the_command_it_names() {
    let output = sgleam().args(["help", "run"]).output().expect("run sgleam");
    assert!(output.status.success());
    let expected = sgleam()
        .args(["run", "--help"])
        .output()
        .expect("run sgleam");
    assert_eq!(output.stdout, expected.stdout);

    // A name that is not a command is not a file to run either.
    let output = sgleam()
        .args(["help", "nosuch"])
        .output()
        .expect("run sgleam");
    let out = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "got: {out}");
    assert!(out.contains("Usage: sgleam COMMAND ..."), "got: {out}");
}

/// Starts `sgleam args` on a `main.gleam` with `source`, in the directory that
/// it returns.
fn spawn_sgleam(
    args: &[&str],
    source: &str,
    stdin: std::process::Stdio,
    stdout: std::process::Stdio,
    stderr: std::process::Stdio,
) -> (tempfile::TempDir, std::process::Child) {
    let dir = tempfile::tempdir().expect("a temporary directory");
    std::fs::write(dir.path().join("main.gleam"), source).expect("write the module");
    let child = std::process::Command::new(assert_cmd::cargo::cargo_bin!("sgleam"))
        .current_dir(dir.path())
        .args(args)
        .arg("main.gleam")
        .stdin(stdin)
        .stdout(stdout)
        .stderr(stderr)
        .spawn()
        .expect("run sgleam");
    (dir, child)
}

/// Sends Ctrl-C to `child`.
#[cfg(unix)]
fn interrupt(child: &std::process::Child) {
    let id = libc::pid_t::try_from(child.id()).expect("a process id");
    // SAFETY: `kill` only sends a signal.
    let _ = unsafe { libc::kill(id, libc::SIGINT) };
}

/// Waits up to `limit` for `child` to end. Past it, kills `child` and gives
/// `None`, so a test that waits for an end fails instead of hanging.
fn wait_or_kill(
    child: &mut std::process::Child,
    limit: std::time::Duration,
) -> Option<std::process::ExitStatus> {
    let end = std::time::Instant::now() + limit;
    loop {
        match child.try_wait().expect("look at sgleam") {
            None if std::time::Instant::now() < end => {
                std::thread::sleep(std::time::Duration::from_millis(20))
            }
            None => break,
            status => return status,
        }
    }
    child.kill().expect("end sgleam");
    child.wait().expect("wait for sgleam");
    None
}

/// Reads the stdout of `child` until it ends with `start`, and returns the
/// stdout, with what follows still to read. Kills `child` and fails if
/// `start` does not come.
#[cfg(unix)]
fn read_until(child: &mut std::process::Child, start: &str) -> std::process::ChildStdout {
    use std::io::Read;

    let mut stdout = child.stdout.take().expect("the stdout of sgleam");
    let end = start.as_bytes().to_vec();
    let (sender, receiver) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let mut printed = vec![];
        let mut byte = [0];
        while !printed.ends_with(&end) {
            if stdout.read_exact(&mut byte).is_err() {
                let printed = String::from_utf8_lossy(&printed).into_owned();
                let _ = sender.send(Err(printed));
                return;
            }
            printed.extend(byte);
        }
        let _ = sender.send(Ok(stdout));
    });
    match receiver.recv_timeout(std::time::Duration::from_secs(30)) {
        Ok(Ok(stdout)) => stdout,
        Ok(Err(printed)) => panic!("sgleam ended before {start:?}: {printed}"),
        Err(_) => {
            child.kill().expect("end sgleam");
            child.wait().expect("wait for sgleam");
            panic!("sgleam did not print {start:?}")
        }
    }
}

/// Waits until a thread of `child` is blocked in a write to stdout. Kills
/// `child` and fails if none is.
#[cfg(target_os = "linux")]
fn wait_for_blocked_write(child: &mut std::process::Child) {
    let tasks = format!("/proc/{}/task", child.id());
    // The file holds "running" for a thread that is not blocked.
    let write = format!("{} 0x1 ", libc::SYS_write);
    let end = std::time::Instant::now() + std::time::Duration::from_secs(30);
    while std::time::Instant::now() < end {
        let blocked = std::fs::read_dir(&tasks)
            .expect("the threads of sgleam")
            .flatten()
            // A thread may end before the read.
            .filter_map(|task| std::fs::read_to_string(task.path().join("syscall")).ok())
            .any(|syscall| syscall.starts_with(&write));
        if blocked {
            return;
        }
        std::thread::sleep(std::time::Duration::from_millis(5));
    }
    child.kill().expect("end sgleam");
    child.wait().expect("wait for sgleam");
    panic!("sgleam did not block in a write to stdout")
}

/// Runs `main.gleam` with `source`, sends it
/// Ctrl-C after its first line, and returns the code and the stderr of
/// sgleam. Stdin stays open, so a read of stdin waits.
#[cfg(unix)]
fn interrupt_run(source: &str) -> (Option<i32>, String) {
    use std::io::Read;
    use std::process::Stdio;

    let (_dir, mut child) = spawn_sgleam(
        &["run"],
        source,
        Stdio::piped(),
        Stdio::piped(),
        Stdio::piped(),
    );
    let _stdin = child.stdin.take();
    let _stdout = read_until(&mut child, "started\n");
    interrupt(&child);
    let status = wait_or_kill(&mut child, std::time::Duration::from_secs(10))
        .expect("sgleam did not end after Ctrl-C");
    let mut err = String::new();
    child
        .stderr
        .take()
        .expect("the stderr of sgleam")
        .read_to_string(&mut err)
        .expect("read the stderr");
    (status.code(), err)
}

#[test]
fn repl_runs_a_world_that_an_earlier_input_made() {
    let (out, err) = run_sgleam_cmd_native_only(
        &["repl", "-q", "-d", "none"],
        Some(indoc! {"
            import sgleam/image
            import sgleam/world
            let w = world.create(0, fn(_) { image.empty }) |> world.on_tick(fn(n) { n + 1 }) |> world.stop_when(fn(n) { n >= 1 })
            w
            1"
        }),
    );
    assert_eq!(out, "//world\nImage\nImage\n1\n");
    assert_eq!(err, "");
}

/// Runs `inputs` in `sgleam repl` with `source` as its module, sends it
/// Ctrl-C when it prints `"started"`, and gives what it prints after that.
#[cfg(unix)]
fn interrupt_repl(source: &str, inputs: &str) -> String {
    interrupt_repl_after("\"started\"\n", source, inputs)
}

/// As `interrupt_repl`, with the Ctrl-C after the text `start`.
#[cfg(unix)]
fn interrupt_repl_after(start: &str, source: &str, inputs: &str) -> String {
    use std::io::{Read, Write};
    use std::process::Stdio;

    let (_dir, mut child) = spawn_sgleam(
        &["repl"],
        source,
        Stdio::piped(),
        Stdio::piped(),
        Stdio::null(),
    );
    let mut stdin = child.stdin.take().expect("the stdin of sgleam");
    stdin
        .write_all(inputs.as_bytes())
        .expect("write the session");
    let mut stdout = read_until(&mut child, start);
    interrupt(&child);
    drop(stdin);
    let reader = std::thread::spawn(move || {
        let mut rest = String::new();
        stdout.read_to_string(&mut rest).expect("read the stdout");
        rest
    });
    let status = wait_or_kill(&mut child, std::time::Duration::from_secs(30))
        .expect("sgleam did not end after Ctrl-C");
    assert_eq!(status.code(), Some(0));
    reader.join().expect("the rest of the stdout")
}

#[cfg(unix)]
#[test]
fn repl_goes_on_after_an_interrupt() {
    let rest = interrupt_repl(
        indoc! {"
            pub fn loop(n: Int) -> Int {
              loop(n + 1)
            }
        "},
        "let x = 1\n{ echo \"started\" loop(x) }\nx\n",
    );
    assert_eq!(rest, "1\n");
}

/// The Ctrl-C comes while the first program of the session makes the text of
/// the value, which has 9 MB, and prints none of it.
#[cfg(unix)]
#[test]
fn repl_goes_on_after_an_interrupt_of_a_print() {
    let rest = interrupt_repl(
        indoc! {"
            import gleam/list

            pub fn ones() -> List(Int) {
              list.repeat(1, 3_000_000)
            }
        "},
        "let x = 1\n{ let l = ones() echo \"started\" l }\nx\n",
    );
    assert_eq!(rest, "1\n");
}

/// The text has 9 MB, which the pipe does not hold, so the print waits for the test
/// to read it when the Ctrl-C comes.
#[cfg(unix)]
#[test]
fn repl_keeps_the_value_of_a_let_after_an_interrupt_of_its_print() {
    let rest = interrupt_repl_after(
        "[1, 1, ",
        indoc! {"
            import gleam/list

            pub fn ones() -> List(Int) {
              list.repeat(1, 3_000_000)
            }

            pub fn size(items: List(Int)) -> Int {
              list.length(items)
            }
        "},
        "let x = [0]\nlet x = ones()\nsize(x)\n",
    );
    assert!(
        rest.ends_with("\n3000000\n"),
        "{}",
        &rest[rest.len().saturating_sub(200)..]
    );
}

/// Runs `inputs` in `sgleam repl`, with a function `overflow` that overflows the
/// stack inside a print of the REPL, which has received the names of the
/// modules. The depth of a value takes no stack, so no value does it.
fn repl_with_a_print_that_overflows(inputs: &str) -> (String, String) {
    let definitions = indoc! {r#"
        import gleam/string
        import sgleam/color as c
        import sgleam/internal/repl
        pub fn overflow() -> Nil { repl.print_text(fn() { string.inspect(overflow()) }, [#("color", "c")]) }
    "#};
    run_sgleam_cmd_native_only(&["repl", "-q"], Some(&format!("{definitions}{inputs}")))
}

/// The first program of the session prints every value, so the names that a
/// print receives have to go when it does not end.
#[test]
fn repl_forgets_the_names_of_a_print_that_overflows() {
    let (out, err) = repl_with_a_print_that_overflows(indoc! {"
        c.red
        overflow()
        string.inspect(c.red)
        c.red"
    });
    let (first, rest) = out.split_once("Stack overflow\n").expect("an overflow");
    assert_eq!(first, "c.red\n");
    let rest: Vec<_> = rest
        .lines()
        .filter(|line| !line.starts_with("  "))
        .collect();
    assert_eq!(rest, [r#""color.red""#, "c.red"]);
    assert_eq!(err, "");
}

/// A print that overflows leaves what it took of the first program, which lives
/// as long as the session.
#[test]
#[ignore = "takes about 45 seconds"]
fn repl_goes_on_after_1000_prints_that_overflow() {
    let inputs = "overflow()\n".repeat(1000) + "c.red";
    let (out, err) = repl_with_a_print_that_overflows(&inputs);
    assert_eq!(out.matches("Stack overflow\n").count(), 1000);
    assert!(out.ends_with("\nc.red\n"), "{out}");
    assert_eq!(err, "");
}

/// Each input makes a stack that no code uses, which takes memory on Windows. On
/// Linux it takes only addresses, so their limit shows how large it is.
#[cfg(target_os = "linux")]
#[test]
fn repl_takes_few_addresses_for_each_input() {
    let output = assert_cmd::Command::new("sh")
        .args(["-c", "ulimit -v 8388608 && exec \"$0\" repl -q"])
        .arg(assert_cmd::cargo::cargo_bin!("sgleam"))
        .write_stdin("1 + 1\n".repeat(200))
        .output()
        .expect("run sgleam");
    assert_eq!(String::from_utf8_lossy(&output.stdout), "2\n".repeat(200));
}

/// A failure of `f` happens in the code of the program that made it, which a
/// later program calls, and the first one prints it.
#[test]
fn repl_prints_the_failure_of_a_closure_of_an_earlier_input() {
    let (out, err) = run_sgleam_cmd(
        &["repl", "-q"],
        Some(indoc! {r#"
            let f = fn(x) { case x { 0 -> panic as "zero" _ -> x } }
            f(1)
            f(0)
            echo f(2)
            f(3)"#
        }),
    );
    assert_eq!(err, "");
    assert!(out.contains("zero"), "{out}");
    assert!(out.ends_with("2\n2\n3\n"), "{out}");
}

/// What the terminal of `script` shows after the alternate screen of a world
/// goes away, or `None` if it never does.
#[cfg(target_os = "linux")]
fn after_the_world(terminal: &str) -> Option<&str> {
    terminal.rsplit_once("\u{1b}[?1049l").map(|(_, rest)| rest)
}

/// Starts `sgleam run -d blocks` on `source` in a terminal, which `script` of
/// util-linux makes.
#[cfg(target_os = "linux")]
fn spawn_in_terminal(source: &str) -> (tempfile::TempDir, std::process::Child) {
    use std::process::Stdio;

    let dir = tempfile::tempdir().expect("a temporary directory");
    std::fs::write(dir.path().join("game.gleam"), source).expect("write the module");
    let command = format!(
        "'{}' run -d blocks game.gleam",
        env!("CARGO_BIN_EXE_sgleam")
    );
    let child = std::process::Command::new("script")
        .current_dir(dir.path())
        .args(["-qec", &command, "/dev/null"])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("run script, of util-linux");
    (dir, child)
}

/// The footer under the frame of a world has fewer lines than this failure.
#[cfg(target_os = "linux")]
#[test]
fn run_prints_the_whole_failure_of_a_world_in_the_terminal() {
    let (_dir, mut child) = spawn_in_terminal(indoc! {r#"
        import sgleam/fill
        import sgleam/image
        import sgleam/world

        pub fn smain() {
          world.create(0, fn(_) { image.square(10, fill.red) })
          |> world.on_tick(fn(_) { panic as "a\nb\nc\nd\ne\nf" })
        }
    "#});
    // The end of stdin would reach the world as a key.
    let _stdin = child.stdin.take();
    wait_or_kill(&mut child, std::time::Duration::from_secs(10)).expect("the world did not end");
    let output = child.wait_with_output().expect("read the terminal");
    let terminal = String::from_utf8_lossy(&output.stdout).replace('\r', "");
    let after = after_the_world(&terminal).expect("the world leaves the screen");
    assert!(
        after.contains("Error at game.gleam (smain:7)\n  a\nb\nc\nd\ne\nf\n"),
        "{after}"
    );
}

/// The program does not see the Ctrl-C while the host compares the images,
/// which takes longer than the time that it has to stop.
#[cfg(target_os = "linux")]
#[test]
fn run_interrupt_in_a_slow_call_gives_the_terminal_back() {
    use std::io::{Read, Write};

    let (_dir, mut child) = spawn_in_terminal(indoc! {"
        import sgleam/fill
        import sgleam/image
        import sgleam/world

        pub fn smain() {
          world.create(0, fn(_) { image.square(10, fill.red) })
          |> world.on_tick(fn(n) {
            let circle = image.circle(4000, fill.red)
            let _ = image.same(circle, image.rotate(circle, 45))
            n
          })
        }
    "});
    let mut stdin = child.stdin.take().expect("the stdin of script");
    let mut stdout = child.stdout.take().expect("the stdout of script");
    let mut terminal = Vec::new();
    let mut buffer = [0; 4096];
    // The first frame is the last thing before the slow calls.
    while !String::from_utf8_lossy(&terminal).contains('\u{2580}') {
        let size = stdout.read(&mut buffer).expect("read the terminal");
        assert_ne!(size, 0, "sgleam ended before the first frame");
        terminal.extend(buffer.iter().take(size));
    }
    std::thread::sleep(std::time::Duration::from_millis(100));
    stdin.write_all(b"\x03").expect("send Ctrl-C");
    wait_or_kill(&mut child, std::time::Duration::from_secs(20))
        .expect("sgleam did not end after Ctrl-C");
    stdout.read_to_end(&mut terminal).expect("read the rest");
    let terminal = String::from_utf8_lossy(&terminal);
    let after = after_the_world(&terminal).expect("the world leaves the screen");
    assert!(after.contains("Interrupted."), "{after}");
}

#[cfg(unix)]
#[test]
fn run_interrupt_stops_the_program() {
    let (code, err) = interrupt_run(indoc! {"
        import sgleam/internal/wasi

        pub fn main() {
          wasi.println(\"started\")
          count(0)
        }

        fn count(n: Int) -> Int {
          count(n + 1)
        }
    "});
    assert_eq!(code, Some(1));
    assert_eq!(err, "Interrupted.\n");
}

// The program waits in a call of WASI and runs no code that sees the
// interrupt.
#[cfg(unix)]
#[test]
fn run_interrupt_stops_a_read_after_a_print() {
    let (code, err) = interrupt_run(indoc! {"
        import sgleam/internal/wasi

        pub fn main() {
          wasi.println(\"started\")
          wasi.stdin_lines()
        }
    "});
    assert_eq!(code, Some(1));
    assert_eq!(err, "Interrupted.\n");
}

// `smain` prints nothing before the read, which comes first. A write of more
// than a pipe holds returns only after the read has begun, and what is left
// in the pipe is read with no call of the host between the lines that could see the
// interrupt.
#[cfg(unix)]
#[test]
fn run_interrupt_stops_a_read_of_stdin() {
    use std::io::{Read, Write};
    use std::process::Stdio;

    let source = indoc! {"
        pub fn smain(input: String) -> String {
          input
        }
    "};
    let (_dir, mut child) = spawn_sgleam(
        &["run"],
        source,
        Stdio::piped(),
        Stdio::piped(),
        Stdio::piped(),
    );
    let mut stdin = child.stdin.take().expect("the stdin of sgleam");
    stdin
        .write_all(&b"x\n".repeat(512 * 1024))
        .expect("write to stdin");
    interrupt(&child);
    let status = wait_or_kill(&mut child, std::time::Duration::from_secs(10))
        .expect("sgleam did not end after Ctrl-C");
    let mut err = String::new();
    child
        .stderr
        .take()
        .expect("the stderr of sgleam")
        .read_to_string(&mut err)
        .expect("read the stderr");
    assert_eq!(status.code(), Some(1));
    assert_eq!(err, "Interrupted.\n");
}

#[test]
fn run_exits_with_1_after_a_failure() {
    let source = indoc! {"
        pub fn main() {
          forever(0)
        }

        fn forever(n: Int) -> Int {
          n + forever(n)
        }
    "};
    let output = run_in_dir(&[("app.gleam", source)], &["run", "app.gleam"], None);
    assert_eq!(output.status.code(), Some(1));
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
    let out = String::from_utf8_lossy(&output.stdout);
    assert!(out.starts_with("Stack overflow\n"), "{out}");
}

// After its first line, the program fills the pipe of stdout, which no one
// reads any more. What it prints fits in the 64 KiB of the pipe, so the first
// write that blocks is the one of the message of the stack overflow.
#[cfg(target_os = "linux")]
#[test]
fn run_interrupt_stops_the_message_of_a_failure() {
    use std::process::Stdio;
    use std::time::Duration;

    let (_dir, mut child) = spawn_sgleam(
        &["run"],
        indoc! {"
            import gleam/string
            import sgleam/internal/wasi

            pub fn main() {
              wasi.println(\"started\")
              wasi.println(string.repeat(\"x\", 65_519))
              forever(0)
            }

            fn forever(n: Int) -> Int {
              n + forever(n)
            }
        "},
        Stdio::null(),
        Stdio::piped(),
        Stdio::null(),
    );
    // Sgleam handles Ctrl-C before the program starts.
    let _stdout = read_until(&mut child, "started\n");
    wait_for_blocked_write(&mut child);
    interrupt(&child);
    let status = wait_or_kill(&mut child, Duration::from_secs(10));
    assert_eq!(status.and_then(|status| status.code()), Some(1));
}

/// The pipe of stdout has no room for the string, and no one reads it.
#[cfg(target_os = "linux")]
#[test]
fn run_interrupt_stops_a_write_to_a_full_stdout() {
    use std::process::Stdio;
    use std::time::Duration;

    let (_dir, mut child) = spawn_sgleam(
        &["run"],
        indoc! {"
            import gleam/string

            pub fn smain() {
              string.repeat(\"x\", 200_000)
            }
        "},
        Stdio::null(),
        Stdio::piped(),
        Stdio::null(),
    );
    // Sgleam handles Ctrl-C before the program starts.
    let _stdout = read_until(&mut child, "x");
    interrupt(&child);
    let status = wait_or_kill(&mut child, Duration::from_secs(10));
    assert_eq!(status.and_then(|status| status.code()), Some(1));
}

/// Runs `sgleam args` on a `main.gleam` with an `smain` and an example, with
/// `stdout`, and returns the code and the stderr.
fn run_with_stdout(args: &[&str], stdout: std::process::Stdio) -> (Option<i32>, String) {
    let source = indoc! {r#"
        import sgleam/check

        pub fn smain() {
          "text"
        }

        pub fn one_examples() {
          check.eq(1, 1)
        }
    "#};
    let null = std::process::Stdio::null();
    let (_dir, child) = spawn_sgleam(args, source, null, stdout, std::process::Stdio::piped());
    let output = child.wait_with_output().expect("wait for sgleam");
    let stderr = String::from_utf8_lossy(&output.stderr).into_owned();
    (output.status.code(), stderr)
}

// Each write to `/dev/full` fails as on a disk with no space.
#[cfg(target_os = "linux")]
#[test]
fn a_write_to_stdout_that_fails_is_an_error() {
    for args in [&["run"][..], &["test"], &["test", "--no-coverage"]] {
        let full = std::fs::OpenOptions::new()
            .write(true)
            .open("/dev/full")
            .expect("open /dev/full");
        let (code, stderr) = run_with_stdout(args, full.into());
        assert_eq!(code, Some(1), "{args:?}");
        assert!(
            stderr.contains("No space left on device"),
            "{args:?}: {stderr}"
        );
    }
}

/// Runs a program that prints for ever, with `stdout`, and returns the code and
/// the stderr. The code is `None` if a signal ended it, also the one that comes
/// after a time limit.
fn print_for_ever(command: &str, stdout: std::process::Stdio) -> (Option<i32>, String) {
    use std::io::Read;
    use std::process::Stdio;
    use std::time::Duration;

    let source = indoc! {"
        pub fn main() {
          forever(0)
        }

        pub fn forever_examples() {
          forever(0)
        }

        fn forever(n: Int) -> Nil {
          echo n
          forever(n + 1)
        }
    "};
    let (_dir, mut child) = spawn_sgleam(&[command], source, Stdio::null(), stdout, Stdio::piped());
    let status = wait_or_kill(&mut child, Duration::from_secs(20));
    let mut stderr = String::new();
    let mut pipe = child.stderr.take().expect("the stderr of sgleam");
    pipe.read_to_string(&mut stderr).expect("read the stderr");
    let status = status.unwrap_or_else(|| panic!("sgleam {command} did not end: {stderr}"));
    (status.code(), stderr)
}

#[cfg(target_os = "linux")]
#[test]
fn a_write_to_stdout_that_fails_ends_a_program_that_never_ends() {
    for command in ["run", "test"] {
        let full = std::fs::OpenOptions::new()
            .write(true)
            .open("/dev/full")
            .expect("open /dev/full");
        let (code, stderr) = print_for_ever(command, full.into());
        assert_eq!(code, Some(1), "{command}: {stderr}");
        let errors = stderr.matches("No space left on device").count();
        assert_eq!(errors, 1, "{command}: {stderr}");
    }
}

// On Unix the signal of the closed pipe ends sgleam. Windows has no signal.
#[test]
fn a_reader_that_closes_stdout_ends_a_program_that_never_ends() {
    let (reader, writer) = std::io::pipe().expect("a pipe");
    drop(reader);
    let (code, stderr) = print_for_ever("run", writer.into());
    assert_ne!(code, Some(0));
    assert_eq!(stderr, "");
}

// The program writes the value of an expression, and the shell what a command
// says. The second input never runs.
#[cfg(target_os = "linux")]
#[test]
fn a_write_to_stdout_that_fails_ends_the_repl() {
    use std::io::Write;
    use std::process::Stdio;

    for input in ["1 + 1\n2\n", ":time 1\n2\n", ":type 1\n2\n"] {
        let full = std::fs::OpenOptions::new()
            .write(true)
            .open("/dev/full")
            .expect("open /dev/full");
        let (_dir, mut child) = spawn_sgleam(
            &["repl", "-q"],
            "",
            Stdio::piped(),
            full.into(),
            Stdio::piped(),
        );
        let mut stdin = child.stdin.take().expect("the stdin of sgleam");
        stdin.write_all(input.as_bytes()).expect("write the inputs");
        drop(stdin);
        let output = child.wait_with_output().expect("wait for sgleam");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{input:?}: {stderr}");
        let errors = stderr.matches("No space left on device").count();
        assert_eq!(errors, 1, "{input:?}: {stderr}");
        assert!(!stderr.contains("Fatal bug"), "{input:?}: {stderr}");
    }
}

// The reader has what it wants, as `head` does, so there is no message. The
// signal of the closed pipe ends sgleam on Unix, and Windows has no signal.
#[test]
fn a_stdout_that_the_reader_closed_has_no_message() {
    let (reader, writer) = std::io::pipe().expect("a pipe");
    drop(reader);
    let (code, stderr) = run_with_stdout(&["run"], writer.into());
    assert_ne!(code, Some(0));
    assert_eq!(stderr, "");
}

// The program reads stdin from WASI, and a `\r\n`
// ends a line as a `\n` does. A `\r` without a `\n` stays in the line.
#[test]
fn smain_stdin_lines() {
    let out = out_in_dir(
        &[(
            "lines.gleam",
            indoc! {"
                pub fn smain(lines: List(String)) {
                  lines
                }
            "},
        )],
        &["run", "lines.gleam"],
        Some("a \"b\"\n\\c\r\n\nd\r"),
    );
    assert_eq!(out, "[\"a \\\"b\\\"\", \"\\\\c\", \"\", \"d\\r\"]\n");
}

// A program receives every line of a stdin that is not UTF-8, here a line of
// Latin-1, bytes of a character that is not whole, and a last line.
#[test]
fn smain_stdin_that_is_not_utf8() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let source = indoc! {"
        pub fn smain(lines: List(String)) {
          lines
        }
    "};
    std::fs::write(dir.path().join("lines.gleam"), source).expect("write the module");
    let output = sgleam()
        .current_dir(dir.path())
        .args(["run", "lines.gleam"])
        .write_stdin(b"\xc3\xa9\na\xe7\xe3o\r\n\xe2\x82\nb\n\xff".to_vec())
        .output()
        .expect("run sgleam");
    assert_eq!(
        String::from_utf8_lossy(&output.stdout),
        "[\"é\", \"a\u{FFFD}\u{FFFD}o\", \"\u{FFFD}\u{FFFD}\", \"b\", \"\u{FFFD}\"]\n"
    );
    assert_eq!(output.status.code(), Some(0));
}

// A read of a directory fails.
#[cfg(unix)]
#[test]
fn smain_stdin_that_fails_to_read() {
    for input in ["String", "List(String)"] {
        let dir = tempfile::tempdir().expect("a temporary directory");
        let source = format!("pub fn smain(input: {input}) {{ input }}");
        std::fs::write(dir.path().join("input.gleam"), source).expect("write the module");
        let stdin = std::fs::File::open(dir.path()).expect("open the directory");
        let output = std::process::Command::new(assert_cmd::cargo::cargo_bin!("sgleam"))
            .current_dir(dir.path())
            .args(["run", "input.gleam"])
            .stdin(stdin)
            .output()
            .expect("run sgleam");
        let stderr = String::from_utf8_lossy(&output.stderr);
        assert!(stderr.contains("error: input not read"), "{stderr}");
        assert_eq!(String::from_utf8_lossy(&output.stdout), "");
        assert_eq!(output.status.code(), Some(1));
    }
}

// An `smain` that only JavaScript runs is an entry point, so the error is the
// target, and not a module without a main function.
#[test]
fn smain_of_another_target() {
    let output = run_in_dir(
        &[(
            "js.gleam",
            indoc! {r#"
                @external(javascript, "./js.mjs", "f")
                fn f() -> Int

                pub fn smain() {
                  f()
                }
            "#},
        )],
        &["run", "js.gleam"],
        None,
    );
    let err = String::from_utf8_lossy(&output.stderr);
    assert!(
        err.contains(
            "`smain` of `js.gleam` uses `js.f`, which the WebAssembly target does not have."
        ),
        "{err}"
    );
}

/// The stderr of `sgleam run` on `app.gleam`, which fails before it runs.
fn run_error(files: &[(&str, &str)]) -> String {
    let output = run_in_dir(files, &["run", "app.gleam"], None);
    assert_eq!(output.status.code(), Some(1));
    assert!(output.stdout.is_empty());
    String::from_utf8_lossy(&output.stderr).into_owned()
}

// The functions of the user on the way are not what is missing. `even` and
// `odd` call each other before one of them calls the function that is.
#[test]
fn run_names_the_missing_function_of_another_module() {
    let err = run_error(&[
        (
            "app.gleam",
            indoc! {r#"
                import wait

                pub fn main() {
                  wait.even(3)
                }
            "#},
        ),
        (
            "wait.gleam",
            indoc! {r#"
                @external(javascript, "./js.mjs", "wait")
                fn wait() -> Int

                pub fn even(n: Int) -> Bool {
                  n == 0 || odd(n - 1)
                }

                fn odd(n: Int) -> Bool {
                  case n {
                    0 -> False
                    _ -> {
                      let next = even(n - 1)
                      let _ = wait()
                      next
                    }
                  }
                }
            "#},
        ),
    ]);
    assert!(
        err.contains("`main` of `app.gleam` uses `wait.wait`, which the"),
        "{err}"
    );
}

#[test]
fn run_names_the_missing_function_of_a_constant() {
    let err = run_error(&[(
        "app.gleam",
        indoc! {r#"
            @external(javascript, "./js.mjs", "f")
            fn f() -> Int

            const g = f

            pub fn smain() {
              g()
            }
        "#},
    )]);
    assert!(
        err.contains("`smain` of `app.gleam` uses `app.f`, which the"),
        "{err}"
    );
}

// The program that runs the examples calls every one of them, so with an
// example that only JavaScript runs it would have no `main`, and would run
// nothing.
#[test]
fn test_example_of_another_target() {
    let output = run_in_dir(
        &[(
            "js.gleam",
            indoc! {r#"
                @external(javascript, "./js.mjs", "f")
                fn f() -> Int

                pub fn a_examples() {
                  assert 1 + 1 == 3
                }

                pub fn b_examples() {
                  f()
                }
            "#},
        )],
        &["test", "js.gleam"],
        None,
    );
    assert_eq!(output.status.code(), Some(1));
    let err = String::from_utf8_lossy(&output.stderr);
    assert!(
        err.contains("`b_examples` of `js.gleam` uses `js.f`, which"),
        "{err}"
    );
}

// The repl writes `Image` when it has nowhere to show one.
#[test]
fn smain_of_an_image_prints_what_the_repl_prints() {
    let source = "import sgleam/image\n\npub fn smain() {\n  image.empty\n}\n";
    let out = out_in_dir(&[("app.gleam", source)], &["run", "app.gleam"], None);
    assert_eq!(out, "Image\n");
}

#[test]
fn smain_that_returns_nil_prints_nothing() {
    let source = "pub fn smain() {\n  Nil\n}\n";
    let output = run_in_dir(&[("app.gleam", source)], &["run", "app.gleam"], None);
    assert_eq!(output.status.code(), Some(0));
    assert_eq!(String::from_utf8_lossy(&output.stdout), "");
}

/// The generation of the program of the third input finds the error, in the
/// first one.
#[test]
fn repl_places_an_error_of_an_earlier_input() {
    let (out, err) = run_sgleam_cmd_native_only(
        &["repl", "-q"],
        Some("type T(a) { T(a, T(#(a, a))) E }\nfn f() { T(1, E) }\nf()\n1"),
    );
    assert_eq!(
        err,
        indoc! {"
            error: Type too large
              ┌─ <repl>:1:1
              │
            1 │ type T(a) { T(a, T(#(a, a))) E }
              │ ^^^^^^^^^

            The type repl1.T(#(#(#(#(#(#(#(#(#(Int, Int), #(Int, Int)), #(#(Int, … is
            too large for the WebAssembly target, which generates code for each type a
            function or a custom type is used with.

            A type grows without bound when a function calls itself, through other
            functions, with a larger type, or when a custom type has a field that is a
            function that returns the same custom type with a larger type.

        "}
    );
    assert_eq!(out, "1\n");
}

#[test]
fn repl_names_the_function_that_the_target_does_not_have() {
    let (out, err) = run_sgleam_cmd_native_only(
        &["repl", "-q"],
        Some("@external(javascript, \"./a.mjs\", \"g\") fn g() -> Int\nfn f() { g() }\nf()\n1"),
    );
    assert_eq!(
        err,
        indoc! {"
            error: Target not supported

            This input uses `g`, which the WebAssembly target does not have.
        "}
    );
    assert_eq!(out, "1\n");
}

/// The build skips a file with a reserved name.
#[test]
fn run_of_a_file_that_is_not_a_module() {
    let source = "pub fn main() {\n  Nil\n}\n";
    for command in ["run", "test"] {
        let output = run_in_dir(&[("gleam.gleam", source)], &[command, "gleam.gleam"], None);
        let err = String::from_utf8_lossy(&output.stderr);
        assert_eq!(output.status.code(), Some(1), "{command}");
        assert!(err.contains("not a module"), "{command}: {err}");
    }
}

/// Only `check.same` draws the images of a failure. `check.eq` takes any type, and
/// shows their text.
#[test]
fn test_draws_the_images_of_a_failed_same() {
    let test = |check| {
        let source = format!(
            "import sgleam/check\nimport sgleam/fill\nimport sgleam/image\n\n\
             pub fn a_examples() {{\n  \
             check.{check}(image.square(4, fill.red), image.square(4, fill.blue))\n}}\n"
        );
        let args = ["test", "-d", "blocks", "app.gleam"];
        let output = run_in_dir(&[("app.gleam", &source)], &args, None);
        assert_eq!(output.status.code(), Some(1), "{check}");
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    let same = test("same");
    assert!(same.contains("Actual  :\n"), "{same}");
    assert!(same.contains("\u{1b}["), "{same}");
    let eq = test("eq");
    assert!(eq.contains("Actual  : Path("), "{eq}");
    assert!(!eq.contains("\u{1b}["), "{eq}");
}

// The engine can have a message of its own for a memory that is full, and it
// would show in the output of the program. The memory takes seconds to fill.
#[test]
#[ignore = "slow"]
fn run_out_of_memory_writes_only_that() {
    let out = out_in_dir(
        &[(
            "full.gleam",
            indoc! {"
                fn fill(xs: List(Int)) -> Nil {
                  fill([1, ..xs])
                }

                pub fn main() {
                  fill([])
                }
            "},
        )],
        &["run", "full.gleam"],
        None,
    );
    assert_eq!(out, "Out of memory\n");
}

#[test]
fn smain_env_args() {
    let out = out_in_dir(
        &[(
            "args.gleam",
            indoc! {"
                import sgleam/env.{type Env}

                pub fn smain(env: Env) {
                  env.args(env)
                }
            "},
        )],
        &["run", "args.gleam", "a b", "\"c\\"],
        None,
    );
    assert_eq!(out, "[\"a b\", \"\\\"c\\\\\"]\n");
}

/// `dirs::data_dir` reads `XDG_DATA_HOME` only on Linux.
#[test]
#[cfg(target_os = "linux")]
fn repl_saves_the_history_on_quit() {
    let data = tempfile::tempdir().expect("a temporary directory");
    sgleam()
        .env("XDG_DATA_HOME", data.path())
        .args(["repl", "-q"])
        .write_stdin("1 + 1\n:quit\n")
        .assert()
        .success();
    let history = std::fs::read_to_string(data.path().join("sgleam").join("history"))
        .expect("the history file");
    assert!(history.contains("1 + 1"), "history: {history:?}");
}

/// What the REPL prints for `input`, with the config and the data of sgleam
/// in the directories given, as `XDG_CONFIG_HOME` and `XDG_DATA_HOME`, which
/// `dirs` reads only on Linux.
#[cfg(target_os = "linux")]
fn repl_with_dirs(
    config: &std::path::Path,
    data: &std::path::Path,
    input: &str,
) -> (String, String) {
    let output = sgleam()
        .env("XDG_CONFIG_HOME", config)
        .env("XDG_DATA_HOME", data)
        .args(["repl", "-q"])
        .write_stdin(input)
        .output()
        .expect("run sgleam");
    (
        String::from_utf8(output.stdout).expect("utf-8 stdout"),
        String::from_utf8(output.stderr).expect("utf-8 stderr"),
    )
}

#[test]
#[cfg(target_os = "linux")]
fn repl_reports_an_unknown_theme_in_the_config() {
    let config = tempfile::tempdir().expect("a temporary directory");
    let data = tempfile::tempdir().expect("a temporary directory");
    std::fs::create_dir(config.path().join("sgleam")).expect("the config dir");
    std::fs::write(config.path().join("sgleam").join("config"), "theme=Light\n")
        .expect("the config file");
    let (out, err) = repl_with_dirs(config.path(), data.path(), "1 + 1\n");
    assert_eq!(out, "2\n");
    assert!(err.contains("Light"), "stderr: {err:?}");
}

#[test]
#[cfg(target_os = "linux")]
fn repl_reports_a_theme_it_cannot_save() {
    let dir = tempfile::tempdir().expect("a temporary directory");
    let data = tempfile::tempdir().expect("a temporary directory");
    let config = dir.path().join("file");
    std::fs::write(&config, "").expect("a file in the place of the config dir");
    let (out, _) = repl_with_dirs(&config, data.path(), ":theme light\n1 + 1\n");
    assert!(out.contains("Could not save the theme"), "stdout: {out:?}");
    assert!(out.ends_with("2\n"), "stdout: {out:?}");
}

#[test]
#[cfg(target_os = "linux")]
fn repl_reports_a_history_it_cannot_save() {
    let config = tempfile::tempdir().expect("a temporary directory");
    let dir = tempfile::tempdir().expect("a temporary directory");
    let data = dir.path().join("file");
    std::fs::write(&data, "").expect("a file in the place of the data dir");
    let (out, err) = repl_with_dirs(config.path(), &data, "1 + 1\n");
    assert_eq!(out, "2\n");
    assert!(err.contains("history"), "stderr: {err:?}");
}

/// What `command` shows on stderr for `source` in the file `name`, which does not
/// compile.
fn compile_error(command: &str, name: &str, source: &str) -> String {
    let dir = tempfile::tempdir().expect("a temporary directory");
    std::fs::write(dir.path().join(name), source).expect("the program");
    let output = sgleam()
        .current_dir(dir.path())
        .args([command, name])
        .output()
        .expect("run sgleam");
    assert!(!output.status.success(), "{command} {name} passes");
    String::from_utf8(output.stderr).expect("utf-8 stderr")
}

/// The name of the file comes before the one of `sgleam/image` or after it, as the
/// compiler takes the modules of a package in the order of their names.
#[test]
fn a_missing_import_of_the_library_has_a_hint_in_every_file() {
    for name in ["a.gleam", "z.gleam"] {
        let error = compile_error("run", name, "pub fn main() {\n  image.circle(1, 2)\n}\n");
        assert!(
            error.contains("Did you mean to import `sgleam/image`?"),
            "{name}: {error}"
        );
    }
}

/// The modules of the library that the file does not import are not in its build,
/// and an error suggests them.
#[test]
fn an_error_suggests_a_module_that_the_file_does_not_import() {
    for command in ["run", "test", "check"] {
        let error = compile_error(command, "a.gleam", "pub fn main() {\n  set.new()\n}\n");
        assert!(
            error.contains("Did you mean to import `gleam/set`?"),
            "{command}: {error}"
        );
    }
}

/// A program with an error is compiled twice.
#[test]
fn a_warning_shows_once() {
    let unused = "import gleam/int\n\npub fn main() {\n  1\n}\n";
    let error = format!("{unused}\npub fn f() {{\n  set.new()\n}}\n");
    let dir = tempfile::tempdir().expect("a temporary directory");
    for (name, source) in [("a.gleam", unused), ("b.gleam", &error)] {
        std::fs::write(dir.path().join(name), source).expect("the program");
    }
    for command in ["run", "test", "check"] {
        for (name, errors) in [("a.gleam", 0), ("b.gleam", 1)] {
            let output = sgleam()
                .current_dir(dir.path())
                .args([command, name])
                .output()
                .expect("run sgleam");
            let text = String::from_utf8(output.stderr).expect("utf-8 stderr");
            let count = |title| text.matches(title).count();
            assert_eq!(
                count("warning: Unused imported module"),
                1,
                "{command}: {text}"
            );
            assert_eq!(count("error: Unknown module"), errors, "{command}: {text}");
        }
    }
}

#[test]
fn an_import_that_does_not_exist_is_an_error() {
    for module in ["missing", "gleam/missing", "sgleam/missing"] {
        let source = format!("import {module}\n\npub fn main() {{\n  1\n}}\n");
        let error = compile_error("run", "a.gleam", &source);
        let message = format!("No module has been found with the name `{module}`.");
        assert_eq!(error.matches(&message).count(), 1, "{module}: {error}");
    }
}

#[test]
fn an_import_cycle_is_an_error() {
    let error = compile_error("run", "a.gleam", "import a\n\npub fn main() {\n  1\n}\n");
    assert_eq!(error.matches("error: Import cycle").count(), 1, "{error}");
}
