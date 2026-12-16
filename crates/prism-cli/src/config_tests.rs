//! `Prism.toml` parsing and project loading.

use std::path::Path;

use super::{Project, parse};
use crate::temp_dir::TempDir;

/// Writes `contents` at `path` under `dir`, making the folders it needs.
fn write(dir: &Path, path: &str, contents: &str) {
    let p = dir.join(path);
    std::fs::create_dir_all(p.parent().unwrap()).unwrap();
    std::fs::write(p, contents).unwrap();
}

#[test]
fn values_keep_hashes_inside_quotes() {
    let c = parse(
        "[app]\nname = \"Todo #1\"   # the title\n[permissions]\ncamera = \"Scan QR #codes\"\n",
    );
    assert_eq!(c["app.name"], "Todo #1");
    assert_eq!(c["permissions.camera"], "Scan QR #codes");
}

#[test]
fn literal_strings_bare_values_and_equals_signs() {
    let c = parse("[app]\nname = 'Single'\n[ios]\nicloud = true\n[x]\nurl = \"a=b\"\n");
    assert_eq!(c["app.name"], "Single");
    assert_eq!(c["ios.icloud"], "true");
    assert_eq!(c["x.url"], "a=b");
}

#[test]
fn sections_are_trimmed_and_keys_without_a_section_are_top_level() {
    let c = parse("top = \"1\"\n[ app ]\n  name=\"x\"\n# [ios]\nteam = \"T\"\n");
    assert_eq!(c[".top"], "1");
    assert_eq!(c["app.name"], "x");
    // The commented-out header does not start a section.
    assert_eq!(c["app.team"], "T");
}

fn project(dir: &TempDir, prism_toml: Option<&str>, cargo_toml: &str) -> Result<Project, String> {
    write(dir, "Cargo.toml", cargo_toml);
    write(dir, "src/lib.rs", "");
    if let Some(p) = prism_toml {
        write(dir, "Prism.toml", p);
    }
    Project::load(dir)
}

const CARGO: &str =
    "[package]\nname = \"my_app\"\nversion = \"2.3.4\"\nedition = \"2024\"\n\n[workspace]\n";

/// #187: hosts for development builds only, checked like `allow_http`.
#[test]
fn network_allow_http_dev_stays_out_of_release_builds() {
    let dir = TempDir::new("http-dev");
    let p = project(
        &dir,
        Some(
            "[network]\nallow_http = [\"shared.dev\"]\nallow_http_dev = [\"192.168.1.20\", \"Shared.dev\"]\n",
        ),
        CARGO,
    )
    .unwrap();
    assert_eq!(p.http_hosts_dev, ["192.168.1.20", "shared.dev"]);
    assert_eq!(p.http_hosts_for(false), ["shared.dev", "192.168.1.20"]);
    assert_eq!(p.http_hosts_for(true), ["shared.dev"]);
    let err = project(
        &dir,
        Some("[network]\nallow_http_dev = [\"http://x.dev\"]\n"),
        CARGO,
    )
    .err()
    .unwrap();
    assert!(err.contains("allow_http"), "{err}");
}

/// #191: associated domains, checked and normalized.
#[test]
fn ios_associated_domains_are_checked() {
    let dir = TempDir::new("assoc");
    let p = project(
        &dir,
        Some(
            "[ios]\nassociated_domains = [\"webcredentials:Example.com\", \"applinks:*.example.com?mode=developer\"]\n",
        ),
        CARGO,
    )
    .unwrap();
    assert_eq!(
        p.associated_domains,
        [
            "webcredentials:example.com",
            "applinks:*.example.com?mode=developer"
        ]
    );
    assert!(
        project(&dir, Some("[app]\nname = \"x\"\n"), CARGO)
            .unwrap()
            .associated_domains
            .is_empty()
    );
    for bad in [
        "example.com",
        "passkeys:example.com",
        "webcredentials:",
        "webcredentials:localhost",
        "webcredentials:https://example.com",
        "applinks:example.com?mode=test",
    ] {
        let toml = format!("[ios]\nassociated_domains = [\"{bad}\"]\n");
        let err = project(&dir, Some(&toml), CARGO)
            .err()
            .unwrap_or_else(|| panic!("{bad} accepted"));
        assert!(err.contains("associated_domains"), "{err}");
    }
}

/// #152: plain-HTTP hosts, checked.
#[test]
fn network_allow_http_lists_hosts() {
    let dir = TempDir::new("http");
    let p = project(
        &dir,
        Some("[network]\nallow_http = [\"Preview.Localhost\", \"192.168.1.20\"]\n"),
        CARGO,
    )
    .unwrap();
    assert_eq!(p.http_hosts, ["preview.localhost", "192.168.1.20"]);
    let none = project(&dir, Some("[app]\nname = \"x\"\n"), CARGO).unwrap();
    assert!(none.http_hosts.is_empty());
    for bad in [
        "http://preview.localhost",
        "preview.localhost:8080",
        "a/b",
        ".x",
        "",
    ] {
        let toml = format!("[network]\nallow_http = [\"{bad}\", \"ok.dev\"]\n");
        let r = project(&dir, Some(&toml), CARGO);
        if bad.is_empty() {
            // Empty entries are dropped by the list parser.
            assert_eq!(r.unwrap().http_hosts, ["ok.dev"]);
        } else {
            let err = r.err().unwrap_or_else(|| panic!("{bad} accepted"));
            assert!(err.contains("allow_http"), "{err}");
        }
    }
}

#[test]
fn every_section_of_prism_toml() {
    let dir = TempDir::new("all");
    write(&dir, "locales/en.json", "{}");
    write(&dir, "locales/fr.json", "{}");
    write(&dir, "locales/notes.txt", "");
    let p = project(
        &dir,
        Some(
            r#"[app]
name = "My App"
package = "my_app"
bundle_id = "com.example.app"
version = "1.0.0"
icon = "art/icon.png"

[permissions]
location = "Finds stores near you."
camera = "Scans receipts."

[ios]
team = "ABCDE12345"
simulator = "iPhone 17"
device = "My iPhone"
icloud = true
"#,
        ),
        CARGO,
    )
    .unwrap();
    assert_eq!(p.name, "My App");
    assert_eq!(p.package, "my_app");
    assert_eq!(p.bundle_id, "com.example.app");
    assert_eq!(p.version, "1.0.0");
    assert_eq!(p.icon, Some(dir.join("art/icon.png")));
    assert_eq!(
        p.permissions,
        [
            ("camera".to_string(), "Scans receipts.".to_string()),
            ("location".into(), "Finds stores near you.".into()),
        ]
    );
    assert_eq!(p.languages, ["en", "fr"]);
    assert_eq!(p.team.as_deref(), Some("ABCDE12345"));
    assert_eq!(p.simulator.as_deref(), Some("iPhone 17"));
    assert_eq!(p.device.as_deref(), Some("My iPhone"));
    assert!(p.icloud);
    assert_eq!(p.root, dir.to_path_buf());
    // `cargo metadata`'s target directory: `CARGO_TARGET_DIR` when the tests
    // run with one, else the project's `target`.
    let target = std::env::var_os("CARGO_TARGET_DIR")
        .and_then(|t| std::path::Path::new(&t).file_name().map(ToOwned::to_owned))
        .unwrap_or_else(|| "target".into());
    assert!(p.target_dir.ends_with(&target), "{:?}", p.target_dir);
}

#[test]
fn defaults_come_from_cargo_toml() {
    let dir = TempDir::new("defaults");
    let p = project(&dir, None, CARGO).unwrap();
    assert_eq!(p.package, "my_app");
    assert_eq!(p.name, "My_app");
    assert_eq!(p.bundle_id, "dev.prism.my-app");
    assert_eq!(p.version, "2.3.4");
    assert_eq!(p.icon, None);
    assert!(p.permissions.is_empty() && p.languages.is_empty());
    assert!(!p.icloud && p.team.is_none());
}

#[test]
fn workspace_versions_and_custom_locale_dirs() {
    let dir = TempDir::new("ws");
    write(&dir, "strings/de.json", "{}");
    let p = project(
        &dir,
        Some("[app]\nlocales = \"strings\"\nicon = \"\"\n[ios]\nicloud = false\n"),
        "[package]\nname = \"w\"\nversion = { workspace = true }\nedition = \"2024\"\n[workspace]\n[workspace.package]\nversion = \"9.9.9\"\n",
    )
    .unwrap();
    // `version = { workspace = true }` is not a version.
    assert_eq!(p.version, "0.1.0");
    assert_eq!(p.languages, ["de"]);
    assert_eq!(p.icon, None, "an empty value is unset");
    assert!(!p.icloud);
}

#[test]
fn a_project_needs_a_package_name() {
    let dir = TempDir::new("nopkg");
    write(&dir, "Prism.toml", "[app]\nname = \"X\"\n");
    let err = Project::load(&dir).err().unwrap();
    assert!(err.contains("package"), "{err}");
}

/// S23: the package and bundle ID name files and become launcher source,
/// so they are checked before any command uses them.
#[test]
fn s23_identifiers_follow_narrow_grammars() {
    let dir = TempDir::new("ids");
    for id in ["com.example.app", "dev.prism.my-app", "org.Example_2.App-3"] {
        let toml = format!("[app]\nbundle_id = \"{id}\"\n");
        assert_eq!(project(&dir, Some(&toml), CARGO).unwrap().bundle_id, id);
    }
    let long = format!("com.{}", "a".repeat(252));
    for id in [
        r#"dev.prism.app\";touch pwned;\""#,
        "dev.prism.$(touch pwned)",
        "dev.prism.a pp",
        "dev..app",
        ".dev.app",
        "dev.app.",
        "app",
        "../../tmp/app",
        "com.example.café",
        long.as_str(),
    ] {
        let toml = format!("[app]\nbundle_id = \"{id}\"\n");
        let err = project(&dir, Some(&toml), CARGO).err();
        assert!(
            err.as_deref().is_some_and(|e| e.contains("bundle_id")),
            "{id}: {err:?}"
        );
    }
    assert_eq!(
        project(
            &dir,
            Some(&format!("[app]\nbundle_id = \"com.{}\"\n", "a".repeat(251))),
            CARGO
        )
        .unwrap()
        .bundle_id
        .len(),
        255
    );

    for pkg in ["my_app", "my-app", "app2", "_x"] {
        let toml = format!("[app]\npackage = \"{pkg}\"\n");
        assert_eq!(project(&dir, Some(&toml), CARGO).unwrap().package, pkg);
    }
    for pkg in [
        "app$(touch pwned)",
        "../app",
        "my app",
        "-p",
        "a;b",
        "app\\n",
    ] {
        let toml = format!("[app]\npackage = \"{pkg}\"\n");
        let err = project(&dir, Some(&toml), CARGO).err();
        assert!(
            err.as_deref().is_some_and(|e| e.contains("[app] package")),
            "{pkg}: {err:?}"
        );
    }
}

#[test]
fn web_islands_and_their_budget() {
    let c =
        parse("[web]\nislands = [\"islands/chart\", 'islands/map'] # two\nisland_budget_kb = 25\n");
    assert_eq!(
        super::parse_list(&c["web.islands"]),
        ["islands/chart", "islands/map"]
    );
    assert_eq!(c["web.island_budget_kb"], "25");
    assert!(super::parse_list("[]").is_empty());
    let dir = TempDir::new("islands");
    let toml = "[package]\nname = \"app\"\nversion = \"0.1.0\"\nedition = \"2021\"\n[workspace]\n";
    let p = project(&dir, Some("[web]\nislands = [\"islands/chart\"]\n"), toml).unwrap();
    assert_eq!(p.islands, [dir.join("islands/chart")]);
    assert_eq!(p.island_budget_kb, 40.);
    let bad = project(&dir, Some("[web]\nisland_budget_kb = \"lots\"\n"), toml);
    assert!(bad.err().unwrap().contains("island_budget_kb"));
}

#[test]
fn a_failing_test_leaves_no_temp_folder() {
    let made = std::sync::Mutex::new(None);
    let failed = std::panic::catch_unwind(|| {
        let dir = crate::temp_dir::TempDir::new("guard");
        std::fs::create_dir_all(dir.join("data")).unwrap();
        std::fs::write(dir.join("data/file"), "x").unwrap();
        *made.lock().unwrap() = Some(dir.to_path_buf());
        panic!("a test that fails (on purpose)");
    });
    assert!(failed.is_err());
    let dir = made.lock().unwrap().take().expect("the folder was made");
    assert!(!dir.exists(), "{} is left behind", dir.display());
}

/// #310: `[app] orientations` for iPhone's Info.plist and Android's activity.
#[test]
fn app_orientations() {
    let load = |toml: Option<&str>| {
        let dir = TempDir::new("orientations");
        project(&dir, toml, CARGO)
    };
    // Unset: iPhone's portrait and both landscapes, Android's default.
    let p = load(None).unwrap();
    assert_eq!(
        p.ios_orientations(),
        [
            "UIInterfaceOrientationPortrait",
            "UIInterfaceOrientationLandscapeLeft",
            "UIInterfaceOrientationLandscapeRight"
        ]
    );
    assert_eq!(p.android_screen_orientation(), None);

    let p = load(Some("[app]\norientations = [\"portrait\"]\n")).unwrap();
    assert_eq!(p.ios_orientations(), ["UIInterfaceOrientationPortrait"]);
    assert_eq!(p.android_screen_orientation(), Some("portrait"));

    for (list, android) in [
        ("\"landscape\"", Some("userLandscape")),
        ("\"landscape-right\"", Some("landscape")),
        ("\"landscape_left\"", Some("reverseLandscape")),
        (
            "\"portrait\", \"portrait_upside_down\"",
            Some("userPortrait"),
        ),
        ("\"upside_down\"", Some("reversePortrait")),
        (
            "\"portrait\", \"landscape\", \"upside_down\"",
            Some("fullUser"),
        ),
        // Mixed, not all four: the system decides on Android.
        ("\"portrait\", \"landscape\"", None),
    ] {
        let p = load(Some(&format!("[app]\norientations = [{list}]\n"))).unwrap();
        assert_eq!(p.android_screen_orientation(), android, "{list}");
    }
    // Duplicates go, the order stays.
    let p = load(Some(
        "[app]\norientations = [\"landscape\", \"landscape_left\", \"portrait\"]\n",
    ))
    .unwrap();
    assert_eq!(
        p.ios_orientations(),
        [
            "UIInterfaceOrientationLandscapeLeft",
            "UIInterfaceOrientationLandscapeRight",
            "UIInterfaceOrientationPortrait"
        ]
    );
    let err = load(Some("[app]\norientations = [\"sideways\"]\n"))
        .err()
        .unwrap();
    assert!(
        err.contains("[app] orientations") && err.contains("sideways"),
        "{err}"
    );
}

/// #318: each `[permissions]` name is one `prism` knows, and those whose
/// code is compiled in only when declared turn on prismsdk's feature,
/// through the key the app depends on prismsdk under.
#[test]
fn permissions_turn_on_prismsdk_features() {
    const TOML: &str = "[permissions]\ncamera = \"Scans receipts.\"\nface_id = \"Unlocks.\"\nlocation_always = \"Tracks runs.\"\ncontacts = \"Finds friends.\"\n";
    let with = |dep: &str| {
        let dir = TempDir::new("features");
        project(
            &dir,
            Some(TOML),
            &format!("{CARGO}\n[dependencies]\n{dep}\n"),
        )
    };
    let p = with("prism = { package = \"prismsdk\", version = \"0.3\" }").unwrap();
    assert_eq!(p.prism_dependency.as_deref(), Some("prism"));
    assert_eq!(
        p.permission_features(),
        ["prism/camera", "prism/face-id", "prism/location-always"]
    );
    let p = with("prismsdk = \"0.3\"").unwrap();
    assert_eq!(p.permission_features()[0], "prismsdk/camera");
    // A dev-dependency compiles no app code.
    let p = with("\n[dev-dependencies]\nprismsdk = \"0.3\"").unwrap();
    assert_eq!(p.prism_dependency, None);
    assert!(p.permission_features().is_empty());

    let dir = TempDir::new("unknown-permission");
    let Err(err) = project(&dir, Some("[permissions]\nlocaton = \"x\"\n"), CARGO) else {
        panic!("an unknown permission loads");
    };
    assert!(
        err.contains("locaton") && err.contains("location_always"),
        "{err}"
    );
}

/// #358: `[android] bundle_id` and its alias `[android] package` override
/// `[app] bundle_id` on Android only, reject setting both at once, fall back
/// to `[app] bundle_id` when unset or empty, and enforce Android package rules
/// (<= 223 bytes, no Java reserved keywords).
#[test]
fn android_package_override_fallback_and_validation() {
    let dir = TempDir::new("android-pkg");

    // Unset: falls back to `[app] bundle_id` (or Cargo-derived default).
    let default = project(&dir, None, CARGO).unwrap();
    assert_eq!(default.bundle_ids.android, None);
    assert_eq!(default.android_package(), "dev.prism.my-app");

    let shared = project(
        &dir,
        Some("[app]\nbundle_id = \"com.example.myApp\"\n"),
        CARGO,
    )
    .unwrap();
    assert_eq!(shared.bundle_id, "com.example.myApp");
    assert_eq!(shared.bundle_ids.android, None);
    assert_eq!(shared.android_package(), "com.example.myApp");

    // Empty string is treated as unset for both `bundle_id` and `package`.
    for key in ["bundle_id", "package"] {
        let toml = format!("[app]\nbundle_id = \"com.example.myApp\"\n[android]\n{key} = \"\"\n");
        let empty = project(&dir, Some(&toml), CARGO).unwrap();
        assert_eq!(empty.bundle_ids.android, None, "{key}");
        assert_eq!(empty.android_package(), "com.example.myApp", "{key}");
    }

    // Setting both `[android] bundle_id` and `[android] package` non-empty is an error.
    let both = project(
        &dir,
        Some("[android]\nbundle_id = \"com.example.one\"\npackage = \"com.example.two\"\n"),
        CARGO,
    )
    .err()
    .unwrap();
    assert!(
        both.contains("[android]") && both.contains("bundle_id") && both.contains("package"),
        "{both}"
    );

    // Setting one non-empty and the other empty succeeds.
    let one_empty = project(
        &dir,
        Some("[android]\nbundle_id = \"com.example.my_app\"\npackage = \"\"\n"),
        CARGO,
    )
    .unwrap();
    assert_eq!(one_empty.android_package(), "com.example.my_app");

    // Both `[android] bundle_id` and `[android] package` work alongside `[app] package` and `[app] bundle_id`.
    for key in ["bundle_id", "package"] {
        let toml = format!(
            "[app]\npackage = \"my_app\"\nbundle_id = \"com.example.myApp\"\n[android]\n{key} = \"com.example.my_app\"\n"
        );
        let overridden = project(&dir, Some(&toml), CARGO).unwrap();
        assert_eq!(overridden.package, "my_app");
        assert_eq!(overridden.bundle_id, "com.example.myApp");
        assert_eq!(
            overridden.bundle_ids.android.as_deref(),
            Some("com.example.my_app")
        );
        assert_eq!(overridden.android_package(), "com.example.my_app");
    }

    // Valid Android package names, including non-keyword words containing keywords or different case.
    for id in [
        "com.example.my_app",
        "com.example.myApp",
        "org.Example_2.App_3",
        "a.b",
        "com.example.classic",
        "com.example.my_class",
        "com.example.Class",
        "com.example.true_story",
    ] {
        for key in ["bundle_id", "package"] {
            let toml = format!("[android]\n{key} = \"{id}\"\n");
            let p = project(&dir, Some(&toml), CARGO).unwrap();
            assert_eq!(p.android_package(), id, "{key}={id}");
        }
    }

    // Android max length is 223 bytes (aapt2 rejects 224 bytes).
    let max_ok = format!("com.{}", "a".repeat(219));
    assert_eq!(max_ok.len(), 223);
    for key in ["bundle_id", "package"] {
        let toml = format!("[android]\n{key} = \"{max_ok}\"\n");
        assert_eq!(
            project(&dir, Some(&toml), CARGO)
                .unwrap()
                .android_package()
                .len(),
            223
        );
    }

    // Invalid Android package names (hyphens, leading digits/underscores, single segment,
    // whitespace, injection, non-ASCII, 224 bytes).
    let too_long = format!("com.{}", "a".repeat(220));
    assert_eq!(too_long.len(), 224);
    for id in [
        "com.example.my-app",
        "com.2example.app",
        "com.example.2app",
        "com._example.app",
        "_com.example.app",
        "app",
        "   ",
        "com..app",
        ".com.app",
        "com.app.",
        r#"dev.prism.app\";touch pwned;\""#,
        "dev.prism.$(touch pwned)",
        "dev.prism.a pp",
        "../../tmp/app",
        "com.example.café",
        too_long.as_str(),
    ] {
        for key in ["bundle_id", "package"] {
            let toml = format!("[android]\n{key} = \"{id}\"\n");
            let err = project(&dir, Some(&toml), CARGO).err();
            let expected_key = format!("[android] {key}");
            assert!(
                err.as_deref().is_some_and(|e| e.contains(&expected_key)),
                "{key}={id}: {err:?}"
            );
        }
    }

    // All 50 Java reserved keywords plus true, false, null are rejected in any segment.
    let java_keywords = [
        "abstract",
        "assert",
        "boolean",
        "break",
        "byte",
        "case",
        "catch",
        "char",
        "class",
        "const",
        "continue",
        "default",
        "do",
        "double",
        "else",
        "enum",
        "extends",
        "final",
        "finally",
        "float",
        "for",
        "goto",
        "if",
        "implements",
        "import",
        "instanceof",
        "int",
        "interface",
        "long",
        "native",
        "new",
        "package",
        "private",
        "protected",
        "public",
        "return",
        "short",
        "static",
        "strictfp",
        "super",
        "switch",
        "synchronized",
        "this",
        "throw",
        "throws",
        "transient",
        "try",
        "void",
        "volatile",
        "while",
        "true",
        "false",
        "null",
    ];
    assert_eq!(java_keywords.len(), 53);
    for kw in java_keywords {
        for id in [
            format!("{kw}.example.app"),
            format!("com.{kw}.app"),
            format!("com.example.{kw}"),
        ] {
            let toml = format!("[android]\nbundle_id = \"{id}\"\n");
            let err = project(&dir, Some(&toml), CARGO).err();
            assert!(
                err.as_deref()
                    .is_some_and(|e| e.contains("[android] bundle_id") && e.contains(kw)),
                "{id}: {err:?}"
            );
        }
    }
}

/// Every platform section supports an optional `bundle_id` override with
/// fallback to `[app] bundle_id` and validation matching `[app] bundle_id`.
#[test]
fn per_platform_bundle_id_overrides_and_validation() {
    use crate::Target;

    let dir = TempDir::new("platform-bundle-ids");

    let all_overridden = project(
        &dir,
        Some(
            r#"[app]
bundle_id = "com.example.shared"

[ios]
bundle_id = "com.example.ios-app"

[macos]
bundle_id = "com.example.mac-app"

[android]
bundle_id = "com.example.android_app"

[linux]
bundle_id = "org.Example_2.Linux-App"

[windows]
bundle_id = "com.example.win-app"

[tvos]
bundle_id = "com.example.tv-app"

[watchos]
bundle_id = "com.example.watch-app"

[visionos]
bundle_id = "com.example.vision-app"
"#,
        ),
        CARGO,
    )
    .unwrap();

    assert_eq!(all_overridden.bundle_id, "com.example.shared");
    assert_eq!(
        all_overridden.bundle_id_for(Target::Ios),
        "com.example.ios-app"
    );
    assert_eq!(
        all_overridden.bundle_id_for(Target::Macos),
        "com.example.mac-app"
    );
    assert_eq!(
        all_overridden.bundle_id_for(Target::Android),
        "com.example.android_app"
    );
    assert_eq!(
        all_overridden.bundle_id_for(Target::Linux),
        "org.Example_2.Linux-App"
    );
    assert_eq!(
        all_overridden.bundle_id_for(Target::Windows),
        "com.example.win-app"
    );
    assert_eq!(
        all_overridden.bundle_id_for(Target::Tvos),
        "com.example.tv-app"
    );
    assert_eq!(
        all_overridden.bundle_id_for(Target::Watchos),
        "com.example.watch-app"
    );
    assert_eq!(
        all_overridden.bundle_id_for(Target::Visionos),
        "com.example.vision-app"
    );
    assert_eq!(
        all_overridden.bundle_id_for(Target::Web),
        "com.example.shared"
    );

    // Non-Android sections accept empty string as fallback, allow hyphenated IDs,
    // and reject invalid values (whitespace-only, shell metacharacters, empty segments, > 255 bytes).
    let long = format!("com.{}", "a".repeat(252));
    for (section, target) in [
        ("ios", Target::Ios),
        ("macos", Target::Macos),
        ("linux", Target::Linux),
        ("windows", Target::Windows),
        ("tvos", Target::Tvos),
        ("watchos", Target::Watchos),
        ("visionos", Target::Visionos),
    ] {
        let empty_toml =
            format!("[app]\nbundle_id = \"com.example.shared\"\n[{section}]\nbundle_id = \"\"\n");
        let fallback = project(&dir, Some(&empty_toml), CARGO).unwrap();
        assert_eq!(fallback.bundle_id_for(target), "com.example.shared");

        let hyphen_toml = format!("[{section}]\nbundle_id = \"org.Example_2.My-App\"\n");
        let valid = project(&dir, Some(&hyphen_toml), CARGO).unwrap();
        assert_eq!(valid.bundle_id_for(target), "org.Example_2.My-App");

        for bad in [
            "   ",
            "app",
            "com..app",
            ".com.app",
            "com.app.",
            "dev.prism.$(touch pwned)",
            r#"dev.prism.app\";touch pwned;\""#,
            "dev.prism.a pp",
            "../../tmp/app",
            "com.example.café",
            long.as_str(),
        ] {
            let toml = format!("[{section}]\nbundle_id = \"{bad}\"\n");
            let err = project(&dir, Some(&toml), CARGO).err();
            let expected_key = format!("[{section}] bundle_id");
            assert!(
                err.as_deref().is_some_and(|e| e.contains(&expected_key)),
                "[{section}] {bad}: {err:?}"
            );
        }
    }
}

#[test]
fn flavor_merge_recursively_merges_tables_and_replaces_scalars_and_arrays() {
    let dir = TempDir::new("flavor-merge");
    let prism_toml = r#"
[app]
name = "My App Dev"
bundle_id = "com.example.app.dev"
build = 1

[push]
enabled = true
apns_environment = "development"

[network]
allow_http = ["dev.local", "shared.local"]
allow_http_dev = ["192.168.1.20"]

[env]
API_URL = "http://localhost:8080"
SHARED_FLAG = "true"

[flavor.prod]
app.name = "My App"
app.bundle_id = "com.example.app"
app.build = 42
push.apns_environment = "production"
network.allow_http = ["cdn.local"]
network.allow_http_dev = []

[flavor.prod.env]
API_URL = "https://api.example.com"
PROD_ONLY = "1"
"#;
    write(&dir, "Cargo.toml", CARGO);
    write(&dir, "src/lib.rs", "");
    write(&dir, "Prism.toml", prism_toml);

    // Base (no flavor) keeps base values.
    let base = Project::load_with_options(&dir, None, None, super::FlavorMode::Normal).unwrap();
    assert_eq!(base.flavor, None);
    assert_eq!(base.available_flavors, ["prod"]);
    assert_eq!(base.name, "My App Dev");
    assert_eq!(base.bundle_id, "com.example.app.dev");
    assert_eq!(base.build.as_deref(), Some("1"));
    assert_eq!(base.version_code().unwrap(), 1);
    assert_eq!(base.push.as_deref(), Some("development"));
    assert_eq!(base.http_hosts, ["dev.local", "shared.local"]);
    assert_eq!(base.http_hosts_dev, ["192.168.1.20"]);
    assert_eq!(
        base.env.get("API_URL").map(String::as_str),
        Some("http://localhost:8080")
    );
    assert_eq!(
        base.env.get("SHARED_FLAG").map(String::as_str),
        Some("true")
    );
    assert!(!base.env.contains_key("PROD_ONLY"));

    // Prod flavor merges tables recursively and replaces scalars and arrays.
    let prod =
        Project::load_with_options(&dir, Some("prod"), None, super::FlavorMode::Normal).unwrap();
    assert_eq!(prod.flavor.as_deref(), Some("prod"));
    assert_eq!(prod.name, "My App");
    assert_eq!(prod.bundle_id, "com.example.app");
    assert_eq!(prod.build.as_deref(), Some("42"));
    // Derived version_code uses the merged build value.
    assert_eq!(prod.version_code().unwrap(), 42);
    // push.enabled = true is inherited from base while apns_environment is overridden.
    assert_eq!(prod.push.as_deref(), Some("production"));
    // Arrays replace rather than concatenate.
    assert_eq!(prod.http_hosts, ["cdn.local"]);
    assert!(prod.http_hosts_dev.is_empty());
    // [env] merges key-by-key.
    assert_eq!(
        prod.env.get("API_URL").map(String::as_str),
        Some("https://api.example.com")
    );
    assert_eq!(
        prod.env.get("SHARED_FLAG").map(String::as_str),
        Some("true")
    );
    assert_eq!(prod.env.get("PROD_ONLY").map(String::as_str), Some("1"));

    // Resolved TOML strips [flavor.*] and is valid standalone Prism.toml.
    let rendered = prod.resolved_toml().unwrap();
    assert!(!rendered.contains("[flavor"), "{rendered}");
    assert!(
        rendered.contains("bundle_id = \"com.example.app\""),
        "{rendered}"
    );
    assert!(
        rendered.contains("API_URL = \"https://api.example.com\""),
        "{rendered}"
    );
    let reparsed: super::Manifest = toml::from_str(&rendered).unwrap();
    assert_eq!(
        reparsed.app.as_ref().and_then(|a| a.bundle_id.as_deref()),
        Some("com.example.app")
    );
}

#[test]
fn merge_happens_before_derived_defaults() {
    let dir = TempDir::new("flavor-defaults");
    let prism_toml = r#"
[flavor.beta]
app.package = "beta_pkg"
"#;
    write(&dir, "Cargo.toml", CARGO);
    write(&dir, "src/lib.rs", "");
    write(&dir, "Prism.toml", prism_toml);

    let beta =
        Project::load_with_options(&dir, Some("beta"), None, super::FlavorMode::Normal).unwrap();
    assert_eq!(beta.package, "beta_pkg");
    assert_eq!(beta.name, "Beta_pkg");
    assert_eq!(beta.bundle_id, "dev.prism.beta-pkg");
}

#[test]
fn strict_validation_checks_base_and_unselected_flavors() {
    let dir = TempDir::new("flavor-strict");
    write(&dir, "Cargo.toml", CARGO);
    write(&dir, "src/lib.rs", "");

    // Typo in unselected [flavor.prod] fails even when loading base (no --flavor).
    write(
        &dir,
        "Prism.toml",
        r#"
[app]
name = "My App"

[flavor.prod]
push.apns_env = "production"
"#,
    );
    let err = Project::load_with_options(&dir, None, None, super::FlavorMode::Normal)
        .err()
        .unwrap();
    assert!(
        err.contains("[flavor.prod]") && err.contains("apns_env"),
        "{err}"
    );

    // Semantic error in unselected flavor fails on load.
    write(
        &dir,
        "Prism.toml",
        r#"
[app]
name = "My App"

[flavor.prod]
app.bundle_id = "not a bundle id"
"#,
    );
    let err = Project::load_with_options(&dir, None, None, super::FlavorMode::Normal)
        .err()
        .unwrap();
    assert!(
        err.contains("[flavor.prod]") && err.contains("bundle_id"),
        "{err}"
    );

    // Unknown field in base fails.
    write(&dir, "Prism.toml", "[app]\nnmae = \"Typo\"\n");
    let err = Project::load_with_options(&dir, None, None, super::FlavorMode::Normal)
        .err()
        .unwrap();
    assert!(err.contains("nmae"), "{err}");

    // Nested [flavor.<name>.flavor] is explicitly rejected.
    write(
        &dir,
        "Prism.toml",
        r#"
[app]
name = "My App"

[flavor.prod.flavor.nested]
app.name = "Nested"
"#,
    );
    let err = Project::load_with_options(&dir, None, None, super::FlavorMode::Normal)
        .err()
        .unwrap();
    assert!(
        err.contains("nested") && err.contains("[flavor.prod.flavor]"),
        "{err}"
    );

    // default_store_flavor inside a flavor is rejected.
    write(
        &dir,
        "Prism.toml",
        r#"
[app]
name = "My App"

[flavor.prod]
app.default_store_flavor = "prod"
"#,
    );
    let err = Project::load_with_options(&dir, None, None, super::FlavorMode::Normal)
        .err()
        .unwrap();
    assert!(err.contains("default_store_flavor"), "{err}");

    // PRISM_FLAVOR cannot be set in [env].
    write(&dir, "Prism.toml", "[env]\nPRISM_FLAVOR = \"prod\"\n");
    let err = Project::load_with_options(&dir, None, None, super::FlavorMode::Normal)
        .err()
        .unwrap();
    assert!(err.contains("PRISM_FLAVOR"), "{err}");
}

#[test]
fn flavor_resolution_unknown_and_store_safety() {
    let dir = TempDir::new("flavor-store");
    write(&dir, "Cargo.toml", CARGO);
    write(&dir, "src/lib.rs", "");

    // 1. Zero-flavor project stays backward compatible on Store mode.
    write(
        &dir,
        "Prism.toml",
        r#"
[push]
enabled = true
apns_environment = "development"

[network]
allow_http_dev = ["192.168.1.20"]
"#,
    );
    let zero = Project::load_with_options(&dir, None, None, super::FlavorMode::Store).unwrap();
    assert_eq!(zero.flavor, None);
    let warnings = zero.check_store_safety(crate::Target::Ios, false).unwrap();
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].contains("apns_environment"), "{warnings:?}");
    // Unknown flavor on zero-flavor project still errors cleanly.
    let err = Project::load_with_options(&dir, Some("prod"), None, super::FlavorMode::Normal)
        .err()
        .unwrap();
    assert!(
        err.contains("unknown flavor") && err.contains("no [flavor.*]"),
        "{err}"
    );

    // 2. default_store_flavor referencing an undeclared flavor fails on load.
    write(
        &dir,
        "Prism.toml",
        r#"
[app]
default_store_flavor = "missing"

[flavor.prod]
app.name = "Prod"
"#,
    );
    let err = Project::load_with_options(&dir, None, None, super::FlavorMode::Normal)
        .err()
        .unwrap();
    assert!(
        err.contains("default_store_flavor") && err.contains("missing") && err.contains("prod"),
        "{err}"
    );

    // 3. Flavor-defined project without default_store_flavor fails on Store mode.
    write(
        &dir,
        "Prism.toml",
        r#"
[push]
enabled = true
apns_environment = "development"

[network]
allow_http_dev = ["192.168.1.20"]

[flavor.dev]
app.name = "Dev"

[flavor.leaky]
push.apns_environment = "production"

[flavor.prod]
push.apns_environment = "production"
network.allow_http_dev = []
"#,
    );
    let err = Project::load_with_options(&dir, None, None, super::FlavorMode::Store)
        .err()
        .unwrap();
    assert!(
        err.contains("dev, leaky, prod")
            && err.contains("--flavor")
            && err.contains("default_store_flavor"),
        "{err}"
    );

    // Unknown flavor lists available flavors.
    let err = Project::load_with_options(&dir, Some("qa"), None, super::FlavorMode::Normal)
        .err()
        .unwrap();
    assert!(
        err.contains("qa") && err.contains("dev, leaky, prod"),
        "{err}"
    );

    // --flavor beats PRISM_FLAVOR.
    let cli_wins =
        Project::load_with_options(&dir, Some("dev"), Some("prod"), super::FlavorMode::Store)
            .unwrap();
    assert_eq!(cli_wins.flavor.as_deref(), Some("dev"));
    // dev has apns_environment = "development" -> hard error on iOS store build.
    let err = cli_wins
        .check_store_safety(crate::Target::Ios, false)
        .unwrap_err();
    assert!(err.contains("apns_environment"), "{err}");

    // leaky has apns = "production" but non-empty allow_http_dev -> hard error.
    let leaky =
        Project::load_with_options(&dir, Some("leaky"), None, super::FlavorMode::Store).unwrap();
    let err = leaky
        .check_store_safety(crate::Target::Ios, false)
        .unwrap_err();
    assert!(
        err.contains("allow_http_dev") && err.contains("192.168.1.20"),
        "{err}"
    );
    let err = leaky
        .check_store_safety(crate::Target::Android, false)
        .unwrap_err();
    assert!(err.contains("allow_http_dev"), "{err}");

    // prod passes both iOS and Android store checks.
    let prod =
        Project::load_with_options(&dir, None, Some("prod"), super::FlavorMode::Store).unwrap();
    assert_eq!(prod.flavor.as_deref(), Some("prod"));
    assert!(
        prod.check_store_safety(crate::Target::Ios, false)
            .unwrap()
            .is_empty()
    );
    assert!(
        prod.check_store_safety(crate::Target::Android, false)
            .unwrap()
            .is_empty()
    );

    // 4. default_store_flavor resolves automatically in Store mode, not in Normal mode.
    write(
        &dir,
        "Prism.toml",
        r#"
[app]
default_store_flavor = "prod"

[push]
enabled = true
apns_environment = "development"

[network]
allow_http_dev = ["192.168.1.20"]

[flavor.prod]
push.apns_environment = "production"
network.allow_http_dev = []
"#,
    );
    let normal = Project::load_with_options(&dir, None, None, super::FlavorMode::Normal).unwrap();
    assert_eq!(normal.flavor, None);
    let store = Project::load_with_options(&dir, None, None, super::FlavorMode::Store).unwrap();
    assert_eq!(store.flavor.as_deref(), Some("prod"));
    assert!(
        store
            .check_store_safety(crate::Target::Ios, false)
            .unwrap()
            .is_empty()
    );
    // Resolved TOML strips default_store_flavor so output is standalone valid TOML.
    let rendered = store.resolved_toml().unwrap();
    assert!(!rendered.contains("default_store_flavor"), "{rendered}");
}

#[test]
fn env_warnings_detect_shadowing_and_secrets_without_leaking_values() {
    let mut env = std::collections::BTreeMap::new();
    env.insert("API_URL".into(), "https://api.example.com".into());
    env.insert("CLIENT_SECRET".into(), "super-secret-value".into());
    env.insert("SIGNING_PRIVATE_KEY".into(), "pem-bytes".into());
    env.insert("DB_PASSWORD".into(), "hunter2".into());
    env.insert("AUTH_TOKEN".into(), "tok-12345".into());
    env.insert("STRIPE_API_KEY".into(), "sk_test_xyz".into());

    let warnings = super::env_warnings(&env, |k| {
        (k == "API_URL").then(|| "http://shell.local".into())
    });
    assert!(
        warnings
            .iter()
            .any(|w| w.contains("API_URL") && w.contains("overrides")),
        "{warnings:?}"
    );
    for key in [
        "CLIENT_SECRET",
        "SIGNING_PRIVATE_KEY",
        "DB_PASSWORD",
        "AUTH_TOKEN",
        "STRIPE_API_KEY",
    ] {
        assert!(
            warnings
                .iter()
                .any(|w| w.contains(key) && w.contains("looks like a secret")),
            "{key}: {warnings:?}"
        );
    }
    // Never print values in warnings.
    for w in &warnings {
        assert!(!w.contains("super-secret-value"), "{w}");
        assert!(!w.contains("hunter2"), "{w}");
        assert!(!w.contains("tok-12345"), "{w}");
        assert!(!w.contains("sk_test_xyz"), "{w}");
        assert!(!w.contains("http://shell.local"), "{w}");
    }
}

#[test]
fn startup_banner_and_artifact_isolation_paths() {
    let mut p = crate::linux::tests::project();
    assert_eq!(
        p.startup_banner(crate::Target::Ios),
        "prism: bundle_id=com.example.app"
    );
    assert_eq!(
        crate::publish::package_path(&p, crate::Target::Ios, false),
        std::path::PathBuf::from("/w/target/ios/iphoneos/My App.ipa")
    );
    assert_eq!(
        crate::publish::package_path(&p, crate::Target::Android, false),
        std::path::PathBuf::from("/w/target/android/release/My App.aab")
    );
    assert_eq!(
        crate::publish::package_path(&p, crate::Target::Macos, false),
        std::path::PathBuf::from("/w/target/macos/My App.pkg")
    );
    assert_eq!(
        crate::islands::out_dir(&p, true),
        std::path::PathBuf::from("/w/target/prism/islands/release")
    );

    assert!(!p.should_announce(false));
    assert!(p.should_announce(true));

    p.flavor = Some("prod".into());
    p.push = Some("production".into());
    p.env
        .insert("API_URL".into(), "https://api.example.com".into());
    p.env
        .insert("SENTRY_DSN".into(), "https://sentry.example.com".into());
    assert!(p.should_announce(false));

    let banner = p.startup_banner(crate::Target::Ios);
    assert_eq!(
        banner,
        "prism: flavor=prod bundle_id=com.example.app apns_environment=production env=[API_URL, SENTRY_DSN]"
    );
    assert!(!banner.contains("https://"), "{banner}");

    p.bundle_ids.android = Some("com.example.android_app".into());
    assert_eq!(
        p.startup_banner(crate::Target::Android),
        "prism: flavor=prod bundle_id=com.example.android_app apns_environment=production env=[API_URL, SENTRY_DSN]"
    );

    assert_eq!(
        crate::publish::package_path(&p, crate::Target::Ios, false),
        std::path::PathBuf::from("/w/target/ios/flavors/prod/iphoneos/My App.ipa")
    );
    assert_eq!(
        crate::publish::package_path(&p, crate::Target::Android, false),
        std::path::PathBuf::from("/w/target/android/flavors/prod/release/My App.aab")
    );
    assert_eq!(
        crate::publish::package_path(&p, crate::Target::Macos, false),
        std::path::PathBuf::from("/w/target/macos/flavors/prod/My App.pkg")
    );
    assert_eq!(
        crate::islands::out_dir(&p, true),
        std::path::PathBuf::from("/w/target/prism/islands/flavors/prod/release")
    );
    assert_eq!(
        p.platform_out_dir("windows"),
        std::path::PathBuf::from("/w/target/windows/flavors/prod")
    );
    assert_eq!(
        p.platform_out_dir("linux"),
        std::path::PathBuf::from("/w/target/linux/flavors/prod")
    );

    let linux_args = crate::linux::docker_args(
        &p,
        Path::new("/w/target/prism/platform"),
        Path::new("/real/linux/flavors/prod"),
    )
    .unwrap();
    let linux_line = linux_args.join(" ");
    assert!(linux_line.contains("-e PRISM_FLAVOR=prod"), "{linux_line}");
    assert!(
        linux_line.contains("-e API_URL=https://api.example.com"),
        "{linux_line}"
    );
}

#[test]
fn counter_example_prism_toml_loads_under_strict_schema() {
    let counter_root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../examples/counter");
    let p = Project::load(&counter_root).unwrap();
    assert_eq!(p.package, "counter");
    assert_eq!(p.bundle_id, "dev.prism.counter");
    assert!(p.available_flavors.is_empty());
    assert!(p.check_store_safety(crate::Target::Ios, false).is_ok());
}

#[test]
fn flavors_integrate_per_platform_bundle_ids_and_warn_on_inherited_overrides() {
    use crate::Target;

    let dir = TempDir::new("flavor-platform-ids");
    write(&dir, "Cargo.toml", CARGO);
    write(&dir, "src/lib.rs", "");

    // Base sets [app] bundle_id plus [android] package and [ios] bundle_id.
    // - `prod` changes [app] bundle_id and overrides [ios] bundle_id, but does NOT
    //   override [android] package -> warns for [android] package only.
    // - `clean` changes [app] bundle_id and overrides both [ios] and [android] -> no warnings.
    // - `cleared` changes [app] bundle_id and clears both with "" -> falls back, no warnings.
    // - `rename_only` does not change [app] bundle_id -> no warnings.
    write(
        &dir,
        "Prism.toml",
        r#"
[app]
bundle_id = "com.example.dev"

[ios]
bundle_id = "com.example.ios-dev"

[android]
package = "com.example.dev_app"

[flavor.prod]
app.bundle_id = "com.example.prod"
ios.bundle_id = "com.example.ios-prod"

[flavor.clean]
app.bundle_id = "com.example.prod"
ios.bundle_id = "com.example.ios-prod"
android.package = "com.example.prod_app"

[flavor.cleared]
app.bundle_id = "com.example.prod_all"
ios.bundle_id = ""
android.package = ""

[flavor.rename_only]
app.name = "Renamed Dev"
"#,
    );

    let prod =
        Project::load_with_options(&dir, Some("prod"), None, super::FlavorMode::Normal).unwrap();
    assert_eq!(prod.bundle_id, "com.example.prod");
    assert_eq!(prod.bundle_id_for(Target::Ios), "com.example.ios-prod");
    assert_eq!(prod.android_package(), "com.example.dev_app");
    assert_eq!(prod.config_warnings.len(), 1, "{:?}", prod.config_warnings);
    assert!(
        prod.config_warnings[0].contains("[android] package")
            && prod.config_warnings[0].contains("com.example.dev_app")
            && prod.config_warnings[0].contains("com.example.prod"),
        "{:?}",
        prod.config_warnings
    );

    let clean =
        Project::load_with_options(&dir, Some("clean"), None, super::FlavorMode::Normal).unwrap();
    assert_eq!(clean.android_package(), "com.example.prod_app");
    assert!(
        clean.config_warnings.is_empty(),
        "{:?}",
        clean.config_warnings
    );

    let cleared =
        Project::load_with_options(&dir, Some("cleared"), None, super::FlavorMode::Normal).unwrap();
    assert_eq!(cleared.bundle_id_for(Target::Ios), "com.example.prod_all");
    assert_eq!(cleared.android_package(), "com.example.prod_all");
    assert!(
        cleared.config_warnings.is_empty(),
        "{:?}",
        cleared.config_warnings
    );

    let rename_only =
        Project::load_with_options(&dir, Some("rename_only"), None, super::FlavorMode::Normal)
            .unwrap();
    assert!(
        rename_only.config_warnings.is_empty(),
        "{:?}",
        rename_only.config_warnings
    );

    // Setting [android] package in base and [android] bundle_id in a flavor
    // leaves both non-empty after merge -> rejected.
    write(
        &dir,
        "Prism.toml",
        r#"
[android]
package = "com.example.base_app"

[flavor.prod]
android.bundle_id = "com.example.prod_app"
"#,
    );
    let err = Project::load_with_options(&dir, None, None, super::FlavorMode::Normal)
        .err()
        .unwrap();
    assert!(
        err.contains("[flavor.prod]")
            && err.contains("[android]")
            && err.contains("bundle_id")
            && err.contains("package"),
        "{err}"
    );
}

#[test]
fn backward_compatible_toml_value_forms_load_in_base_and_flavors() {
    let dir = TempDir::new("compat-forms");
    write(&dir, "Cargo.toml", CARGO);
    write(&dir, "src/lib.rs", "");
    write(
        &dir,
        "Prism.toml",
        r#"
[app]
uses_encryption = "false"
orientations = "portrait"
build = "7"

[ios]
icloud = "true"
sign_in_with_apple = "false"
associated_domains = "webcredentials:example.com"
deployment_target = 18

[macos]
deployment_target = 14.0

[push]
enabled = "true"
apns_environment = "development"

[store]
enabled = "true"

[privacy]
tracking = "false"

[privacy.apis]
user_defaults = "CA92.1"

[privacy.collected]
email_address = "app_functionality"

[network]
allow_http = "preview.localhost"
allow_http_dev = "192.168.1.20"

[web]
islands = "islands/chart"
island_budget_kb = "40"

[flavor.prod]
app.uses_encryption = "true"
app.orientations = "landscape"
ios.deployment_target = 18.2
web.island_budget_kb = "55.5"
push.apns_environment = "production"
network.allow_http_dev = ""
"#,
    );

    let base = Project::load_with_options(&dir, None, None, super::FlavorMode::Normal).unwrap();
    assert_eq!(base.uses_encryption, Some(false));
    assert_eq!(base.ios_orientations(), ["UIInterfaceOrientationPortrait"]);
    assert_eq!(base.build.as_deref(), Some("7"));
    assert!(base.icloud);
    assert!(!base.apple_sign_in);
    assert_eq!(base.associated_domains, ["webcredentials:example.com"]);
    assert_eq!(base.push.as_deref(), Some("development"));
    assert!(base.store);
    assert_eq!(base.http_hosts, ["preview.localhost"]);
    assert_eq!(base.http_hosts_dev, ["192.168.1.20"]);
    assert_eq!(base.islands, [dir.join("islands/chart")]);
    assert_eq!(base.island_budget_kb, 40.0);
    let dep = |p: &Project, var: &str| {
        p.deployment_targets
            .iter()
            .find(|(k, _)| *k == var)
            .unwrap()
            .1
            .clone()
    };
    assert_eq!(dep(&base, "IPHONEOS_DEPLOYMENT_TARGET"), "18");
    assert_eq!(dep(&base, "MACOSX_DEPLOYMENT_TARGET"), "14.0");

    let prod =
        Project::load_with_options(&dir, Some("prod"), None, super::FlavorMode::Normal).unwrap();
    assert_eq!(prod.uses_encryption, Some(true));
    assert_eq!(prod.android_screen_orientation(), Some("userLandscape"));
    assert_eq!(dep(&prod, "IPHONEOS_DEPLOYMENT_TARGET"), "18.2");
    assert_eq!(prod.island_budget_kb, 55.5);
    assert!(prod.http_hosts_dev.is_empty());
}

#[test]
fn env_rejects_reserved_control_variable_names() {
    let dir = TempDir::new("env-reserved");
    write(&dir, "Cargo.toml", CARGO);
    write(&dir, "src/lib.rs", "");

    for key in [
        "PRISM_FLAVOR",
        "PRISM_HTTP_HOSTS",
        "PRISM_BUNDLE_ID",
        "prism_http_hosts",
        "CARGO_TARGET_DIR",
        "CARGO_ENCODED_RUSTFLAGS",
        "cargo_home",
        "RUSTFLAGS",
        "rustflags",
        "RUSTC",
        "RUSTC_WRAPPER",
        "rustc_workspace_wrapper",
        "PATH",
        "Path",
        "path",
    ] {
        write(&dir, "Prism.toml", &format!("[env]\n{key} = \"x\"\n"));
        let err = Project::load(&dir).err().unwrap_or_else(|| {
            panic!("reserved env key {key} should be rejected");
        });
        assert!(
            err.contains(key) || err.contains("PRISM_FLAVOR"),
            "{key}: {err}"
        );

        write(
            &dir,
            "Prism.toml",
            &format!("[flavor.prod.env]\n{key} = \"x\"\n"),
        );
        let err = Project::load(&dir).err().unwrap_or_else(|| {
            panic!("reserved flavor env key {key} should be rejected");
        });
        assert!(err.contains("[flavor.prod]"), "{key}: {err}");
    }

    // Legitimate keys sharing substrings are still allowed.
    write(
        &dir,
        "Prism.toml",
        "[env]\nAPI_URL = \"https://api.example.com\"\nBASE_PATH = \"/v1\"\nMY_CARGO_ID = \"42\"\nMY_PRISM_FLAG = \"1\"\n",
    );
    let ok = Project::load(&dir).unwrap();
    assert_eq!(ok.env.len(), 4);
}

#[test]
fn store_safety_ignores_apns_environment_when_push_is_disabled() {
    let dir = TempDir::new("push-disabled-store");
    write(&dir, "Cargo.toml", CARGO);
    write(&dir, "src/lib.rs", "");

    // Push explicitly disabled (`enabled = false`) with apns_environment = "development".
    write(
        &dir,
        "Prism.toml",
        r#"
[push]
enabled = false
apns_environment = "development"

[flavor.prod]
app.name = "Prod"
"#,
    );
    let prod =
        Project::load_with_options(&dir, Some("prod"), None, super::FlavorMode::Store).unwrap();
    assert_eq!(prod.push, None);
    assert!(
        prod.check_store_safety(crate::Target::Ios, false)
            .unwrap()
            .is_empty()
    );

    // Push `enabled` omitted with apns_environment = "development" -> push is still disabled.
    write(
        &dir,
        "Prism.toml",
        r#"
[push]
apns_environment = "development"

[flavor.prod]
app.name = "Prod"
"#,
    );
    let prod =
        Project::load_with_options(&dir, Some("prod"), None, super::FlavorMode::Store).unwrap();
    assert_eq!(prod.push, None);
    assert!(
        prod.check_store_safety(crate::Target::Ios, false)
            .unwrap()
            .is_empty()
    );

    // Zero-flavor project with push disabled does not warn either.
    write(
        &dir,
        "Prism.toml",
        "[push]\napns_environment = \"development\"\n",
    );
    let zero = Project::load_with_options(&dir, None, None, super::FlavorMode::Store).unwrap();
    assert_eq!(zero.push, None);
    assert!(
        zero.check_store_safety(crate::Target::Ios, false)
            .unwrap()
            .is_empty()
    );
}

#[test]
fn flavor_names_must_be_lowercase_ascii() {
    let dir = TempDir::new("flavor-case");
    write(&dir, "Cargo.toml", CARGO);
    write(&dir, "src/lib.rs", "");

    for bad in ["Prod", "PROD", "devA", "-prod", "_prod", "prod.1"] {
        write(
            &dir,
            "Prism.toml",
            &format!("[flavor.\"{bad}\"]\napp.name = \"X\"\n"),
        );
        let err = Project::load(&dir).err().unwrap_or_else(|| {
            panic!("flavor name {bad:?} should be rejected");
        });
        assert!(err.contains("lowercase"), "{bad}: {err}");
    }

    write(
        &dir,
        "Prism.toml",
        "[flavor.dev]\napp.name = \"D\"\n[flavor.beta-1]\napp.name = \"B\"\n[flavor.qa_2]\napp.name = \"Q\"\n[flavor.2026-prod]\napp.name = \"P\"\n",
    );
    let ok = Project::load(&dir).unwrap();
    assert_eq!(ok.available_flavors, ["2026-prod", "beta-1", "dev", "qa_2"]);
}
