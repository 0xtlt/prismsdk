use super::*;
use quote::format_ident;

fn generated(text: &str, guest: bool) -> (String, Vec<String>, Vec<String>) {
    let sdk = format_ident!("my_sdk");
    let mut source = rewrite::Source {
        relative: "src/résumé.rs",
        sdk: &sdk,
        guest,
        changes: Default::default(),
    };
    let mut scope = discover::Scope::default();
    scope.deps.insert("cpu".into());
    let file = syn::parse_file(text).unwrap();
    source.visit(&file.items, &scope, "");
    let ids = source.changes.methods.clone();
    let issues = source.changes.issues.clone();
    let out = source.changes.apply(text.to_owned()).unwrap();
    syn::parse_file(&out).unwrap_or_else(|e| panic!("{e}\n{out}"));
    (out, ids, issues)
}

#[test]
fn only_native_bodies_change_and_both_builds_agree_on_the_contract() {
    let text = r#"
// Préserver l'UTF-8 et les commentaires.
mod nested {
    use std::{thread as pool, thread::spawn as launch};
    use cpu as special;
    struct Data { value: u32 }
    impl Data {
        fn advance(&mut self, n: u32) -> u32 {
            self.value += pool::spawn(move || n).join().unwrap();
            self.value
        }
        fn running(&self) -> bool { special::verify(self.value) }
        fn ready() -> bool { launch(|| true).join().unwrap() }
        fn ordinary<T>(&self, v: T) -> T { v }
    }
    fn name() -> String { format!("{:?}", pool::current().id()) }
    fn looks_native() -> &'static str { "std::thread::spawn" }
}
"#;
    let (host, ids, issues) = generated(text, false);
    assert!(issues.is_empty());
    assert_eq!(ids.len(), 4);
    assert!(ids.iter().all(|id| native::valid_id(id)));
    assert_eq!(host.matches("submit !").count(), 4);
    assert!(host.contains("pool::spawn(move || n)"));
    let (guest, imports, issues) = generated(text, true);
    assert!(issues.is_empty());
    assert_eq!(imports, ids);
    assert_eq!(guest.matches("__prism_native_call !").count(), 4);
    assert!(!guest.contains("pool::spawn(move || n)"));
    assert!(guest.contains("fn ordinary<T>(&self, v: T) -> T { v }"));
    assert!(guest.contains("std::thread::spawn"));
    assert!(guest.contains("résumé") || guest.contains("Préserver"));
    let changed = text.replace("move || n", "move || n + 1");
    assert_ne!(generated(&changed, true).1[0], ids[0]);
    let fields = text.replace("value: u32", "value: u64");
    assert_ne!(generated(&fields, true).1[0], ids[0]);
    let portable = text.replace("fn ordinary", "fn another");
    assert_eq!(generated(&portable, true).1, ids);
    let cosmetic = text.replace("pool::spawn", "pool :: spawn");
    assert_eq!(generated(&cosmetic, true).1, ids);
}

#[test]
fn qualify_trait_methods_and_report_unsupported_receivers_before_a_tap() {
    let text = r#"
        struct Form(u32);
        trait Login { fn submit(&mut self, n: u32) -> u32; }
        impl Form { fn submit(&mut self, _n: u32) -> u32 { 0 } }
        impl Login for Form {
            fn submit(&mut self, n: u32) -> u32 {
                self.0 += std::thread::spawn(move || n).join().unwrap();
                self.0
            }
        }
        impl<T> Login for Table<T> {
            fn submit(&mut self, n: u32) -> u32 {
                std::thread::spawn(move || n).join().unwrap()
            }
        }
        #[test]
        fn helper() { std::thread::spawn(|| ()).join().unwrap(); }
    "#;
    let (host, ids, issues) = generated(text, false);
    assert_eq!(ids.len(), 1);
    assert!(ids[0].starts_with("Form::Login::submit/"));
    assert!(host.contains("< Form as Login > :: submit"));
    assert!(host.contains("& mut __prism_self"));
    assert!(!host.contains("compile_error"));
    let (guest, imports, problems) = generated(text, true);
    assert_eq!(imports, ids);
    assert_eq!(issues, problems);
    assert_eq!(issues.len(), 1);
    assert!(issues[0].contains("concrete implementation"));
    assert_eq!(guest.matches("compile_error !").count(), 1);
    assert!(guest.contains("fn submit(&mut self, _n: u32) -> u32 { 0 }"));
    assert_ne!(ids, generated(&text.replace("Login", "SignIn"), true).1);
}

#[test]
fn drop_only_unavailable_branches_of_grouped_imports() {
    let text = r#"
        use core::{arch::aarch64::uint8x16_t as Bits, mem::size_of};
        use {cpu as device, std::{time::Duration, thread as pool}};
        fn width() -> u32 { size_of::<Bits>() as u32 }
        fn prefix() -> String { device::name() }
        fn worker() -> u32 { pool::spawn(|| 5).join().unwrap() }
        fn portable() -> Duration { Duration::from_secs(size_of::<u8>() as u64) }
    "#;
    let (host, ids, issues) = generated(text, false);
    assert!(issues.is_empty());
    assert_eq!(ids.len(), 3);
    assert!(host.contains("uint8x16_t as Bits"));
    let (guest, imports, issues) = generated(text, true);
    assert!(issues.is_empty());
    assert_eq!(ids, imports);
    assert!(!guest.contains("uint8x16_t") && !guest.contains("cpu as device"));
    assert!(guest.contains("mem :: size_of") && guest.contains("time :: Duration"));
    assert!(guest.contains("allow(unused_imports)"));
    assert!(guest.contains("Duration::from_secs(size_of::<u8>() as u64)"));
}

#[test]
fn rejects_borrowed_handles_and_does_not_wrap_the_entire_screen() {
    let src = r#"
struct View { state: Rc<NativeObject> }
impl View {
    fn status(&self) -> bool { std::thread::spawn(|| true).join().unwrap() }
    fn handle(&mut self) { self.status(); }
}
fn borrow<T>(arg: T) -> T { std::thread::spawn(move || arg).join().unwrap() }
fn platform() -> String { std::fs::read_to_string("config").unwrap() }
"#;
    let (host, methods, issues) = generated(src, false);
    assert_eq!(host, src);
    assert!(methods.is_empty());
    assert_eq!(issues.len(), 2);
    let (guest, _, _) = generated(src, true);
    assert_eq!(guest.matches("compile_error !").count(), 2);
    assert!(guest.contains("View::status"));
    assert!(guest.contains("fn handle(&mut self) { self.status(); }"));
    assert!(guest.contains("std::fs::read_to_string"));
}

#[test]
fn compile_time_resources_stay_relative_to_the_original_file() {
    let source = r#"fn x() { println!("{}", include_str!("../name.txt")); let _ = include_bytes!("/usr/data"); }"#;
    let rebased = rewrite::includes(Path::new("src/pages/title.rs"), source).unwrap();
    assert!(rebased.contains("CARGO_MANIFEST_DIR") && rebased.contains("src/pages"));
    assert!(rebased.contains(r#"include_bytes!("/usr/data")"#));
    if cfg!(windows) {
        let paths = r##"fn files() {
            include_bytes!(r"\rooted\data");
            include_str!(r"C:\app\name.txt");
            include_bytes!(r"\\server\share\data");
            include!(r"C:generated.rs");
        }"##;
        assert_eq!(
            rewrite::includes(Path::new("src/lib.rs"), paths).unwrap(),
            paths
        );
    }
}

#[test]
fn private_record_fields_contribute_to_the_binding_without_derives() {
    let text = r#"
        struct Query(String);
        struct Answer { value: u32 }
        fn lookup(query: &Query) -> Result<Answer, String> {
            Ok(Answer { value: cpu::lookup(&query.0) })
        }
    "#;
    let (host, ids, issues) = generated(text, false);
    assert_eq!(ids.len(), 1);
    assert!(issues.is_empty());
    let (guest, imports, _) = generated(text, true);
    assert_eq!(ids, imports);
    assert!(!host.contains("derive") && !guest.contains("derive"));
    for changed in [
        text.replace("String);", "u32);"),
        text.replace("u32", "u64"),
    ] {
        assert_ne!(ids, generated(&changed, true).1);
    }
}

#[test]
fn respect_an_explicit_portable_implementation() {
    let source = r#"
        #[cfg(not(target_arch = "wasm32"))]
        fn computed() -> u32 { std::thread::spawn(|| 5).join().unwrap() }
        #[cfg(target_arch = "wasm32")]
        fn computed() -> u32 { 5 }
        fn local() -> u32 {
            #[cfg(not(target_arch = "wasm32"))]
            { return std::thread::spawn(|| 5).join().unwrap(); }
            #[cfg(target_arch = "wasm32")]
            { 5 }
        }
    "#;
    for guest in [false, true] {
        let (output, ids, issues) = generated(source, guest);
        assert_eq!(output, source);
        assert!(ids.is_empty() && issues.is_empty());
    }
}

#[test]
fn target_dependencies_are_native_only_if_they_are_absent_on_wasi() {
    let manifest = toml::from_str::<toml::Value>(
        r#"
[dependencies]
shared = "1"
[target.'cfg(not(target_arch = "wasm32"))'.dependencies]
native-lib = "1"
shared = "2"
[target.'cfg(target_os = "wasi")'.dependencies]
guest = "1"
"#,
    )
    .unwrap();
    assert_eq!(
        discover::dependencies(&manifest),
        BTreeSet::from(["native_lib".into()])
    );
}

#[test]
fn native_record_is_checked_for_required_imports_only() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("login");
    crate::new::create(root.to_str().unwrap(), None).unwrap();
    let mut p = Project::load(&root).unwrap();
    super::super::publish::init(
        &p,
        &dir.path().join("key.der"),
        "https://example.org/update".into(),
    )
    .unwrap();
    p = Project::load(&root).unwrap();
    p.target_dir = dir.path().join("build");
    let file = root.join("src/lib.rs");
    let original = "mod nested; fn number() -> u32 { std::thread::spawn(|| 5).join().unwrap() }";
    fs::write(&file, original).unwrap();
    fs::write(
        root.join("src/nested.rs"),
        "fn ok() -> bool { std::thread::spawn(|| true).join().unwrap() }",
    )
    .unwrap();
    let plan = Plan::load(&p).unwrap().unwrap();
    built(&p, true).unwrap();
    let src = Overlay::prepare(&p, true).unwrap();
    let methods: Vec<_> = src.methods.iter().cloned().collect();
    assert_eq!(methods.len(), 2);
    verify(&p, &plan, &methods[..1]).unwrap();
    assert!(verify(&p, &plan, &["other/missing".into()]).is_err());
    let base = src.emit(&p, true).unwrap().unwrap();
    assert!(
        fs::read_to_string(base.join("src/nested.rs"))
            .unwrap()
            .contains("__prism_native_call")
    );
    assert_eq!(fs::read_to_string(&file).unwrap(), original);
    fs::write(&file, original.replace("|| 5", "|| 9")).unwrap();
    built(&p, false).unwrap();
    let changed = Overlay::prepare(&p, true).unwrap();
    let modified: Vec<_> = changed.methods.into_iter().collect();
    assert!(verify(&p, &plan, &modified).is_err());
    verify(&p, &plan, &methods).unwrap();
    fs::remove_file(root.join("src/nested.rs")).unwrap();
    let next = Overlay::prepare(&p, true)
        .unwrap()
        .emit(&p, true)
        .unwrap()
        .unwrap();
    assert_ne!(base, next);
    assert!(!next.join("src/nested.rs").exists());
}
