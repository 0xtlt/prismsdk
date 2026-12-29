//! `Prism.toml`: the app's name, bundle id, icon, platform settings, compile-time
//! `[env]` variables, and build flavors (`[flavor.<name>]`).
//!
//! ```toml
//! [app]
//! name = "Counter"              # display name
//! package = "counter"           # cargo package (default: the Cargo.toml's)
//! bundle_id = "com.example.counter"
//! version = "1.0.0"
//! icon = "icon.png"             # 1024×1024 PNG
//! build = 7                     # build number: CFBundleVersion, Android versionCode
//! category = "public.app-category.productivity"  # App Store category (macOS needs one)
//! uses_encryption = false       # export compliance (ITSAppUsesNonExemptEncryption)
//! description = "Counts things" # Linux packages
//! orientations = ["portrait"]   # iPhone and Android phones (default: every one; iPad keeps every one)
//! default_store_flavor = "prod" # default flavor for --store / publish when flavors are defined
//!
//! [android]
//! bundle_id = "com.example.counter_app"  # optional Android applicationId (alias: `package`; default: [app] bundle_id)
//! version_code = 7              # instead of [app] build
//! track = "internal"            # `prism publish android` (internal, alpha, beta, production)
//!
//! [linux]
//! bundle_id = "com.example.counter-linux"  # optional per-platform override (every platform section accepts `bundle_id`)
//! maintainer = "Jane <jane@example.com>"  # .deb Maintainer
//!
//! [windows]
//! publisher = "Example Ltd"     # the executable's CompanyName
//! package_publisher = "CN=Example Ltd, O=Example Ltd, C=FR"  # MSIX Publisher (default: the
//!                               # signing certificate's subject, else CN=<publisher>)
//!
//! [permissions]               # why the app asks (shown by the system); on Apple
//! location = "Shows todos near you."  # platforms each one also builds its code in
//! camera = "Takes a photo for a todo."
//!
//! [privacy]                   # the App Store privacy manifest (see `privacy.rs`)
//! tracking = false
//!
//! [push]                      # remote push notifications
//! enabled = true                # aps-environment, background pushes, Android receivers
//! apns_environment = "development"  # "production" for TestFlight / App Store builds
//! google_services = "google-services.json"  # Android: FCM (else UnifiedPush only)
//! vapid_public_key = "BKv…"     # Web Push (or PRISM_VAPID_PUBLIC_KEY)
//! wns_remote_id = "…"           # Windows (MSIX): the Entra app's object id (a GUID)
//! wns_app_id = "…"              # Windows (MSIX): the Entra app's application (client) id
//!
//! [store]                     # in-app purchases through the platform's store (#306)
//! enabled = true                # Android: bundles Google Play Billing (Apple: prismsdk's `purchases` feature)
//!
//! [ios]
//! team = "ABCDE12345"           # Apple team for real devices
//! simulator = "iPhone 17"       # default simulator
//! device = "My iPhone"          # default device (instead of a simulator)
//! sign_in_with_apple = true     # the com.apple.developer.applesignin entitlement
//! associated_domains = ["webcredentials:example.com"]  # passkeys, universal links
//! deployment_target = "17.0"    # oldest iOS/iPadOS (IPHONEOS_DEPLOYMENT_TARGET)
//!
//! [macos]                       # also [tvos], [watchos], [visionos]
//! deployment_target = "13.0"    # MACOSX_ (TVOS_, WATCHOS_, XROS_) DEPLOYMENT_TARGET
//!
//! [network]
//! allow_http = ["preview.localhost"]  # plain-HTTP hosts (and their subdomains)
//! allow_http_dev = ["192.168.1.20"]   # the same, in development builds only (not --release)
//!
//! [web]
//! islands = ["islands/chart"]   # WASM island crates
//! island_budget_kb = 40         # gzip, per island: `prism build web` fails above
//!
//! [env]                         # public compile-time env vars (option_env! / env!)
//! API_URL = "http://localhost:8080"
//!
//! [flavor.prod]                 # overrides base config recursively; arrays replace
//! push.apns_environment = "production"
//! network.allow_http_dev = []
//!
//! [flavor.prod.env]
//! API_URL = "https://api.example.com"
//! ```
//!
//! Deployment targets default to iOS 17, tvOS 17, watchOS 10, visionOS 26 and
//! macOS 13; the environment variable wins when it is set.

use std::collections::{BTreeMap, HashMap};
use std::fmt;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

use crate::Target;

/// Optional per-platform `bundle_id` overrides in `Prism.toml`.
/// Every platform falls back to `[app] bundle_id` when its override is unset or empty.
#[derive(Default, Debug, Clone, PartialEq, Eq)]
pub struct PlatformBundleIds {
    pub ios: Option<String>,
    pub macos: Option<String>,
    pub android: Option<String>,
    pub linux: Option<String>,
    pub windows: Option<String>,
    pub tvos: Option<String>,
    pub watchos: Option<String>,
    pub visionos: Option<String>,
}

/// How `--flavor` / `PRISM_FLAVOR` / `[app] default_store_flavor` are resolved.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FlavorMode {
    /// Normal run/dev/build/config: `--flavor` -> `PRISM_FLAVOR` -> base (`None`).
    Normal,
    /// Store build (`--store`, `android --aab`, `publish`):
    /// - If `Prism.toml` defines no `[flavor.*]` tables: unchanged (`None`).
    /// - Otherwise: `--flavor` -> `PRISM_FLAVOR` -> `[app] default_store_flavor` -> error.
    Store,
}

/// A TOML scalar that accepts either a string or an integer (such as `[app] build`
/// or `[android] version_code`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StringOrInt {
    String(String),
    Int(i64),
}

impl StringOrInt {
    pub fn as_non_empty_string(&self) -> Option<String> {
        match self {
            StringOrInt::String(s) if s.is_empty() => None,
            StringOrInt::String(s) => Some(s.clone()),
            StringOrInt::Int(n) => Some(n.to_string()),
        }
    }
}

impl Serialize for StringOrInt {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        match self {
            StringOrInt::String(s) => serializer.serialize_str(s),
            StringOrInt::Int(n) => serializer.serialize_i64(*n),
        }
    }
}

impl<'de> Deserialize<'de> for StringOrInt {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;
        impl<'de> de::Visitor<'de> for Visitor {
            type Value = StringOrInt;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a string or an integer")
            }
            fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
                Ok(StringOrInt::Int(v))
            }
            fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
                i64::try_from(v)
                    .map(StringOrInt::Int)
                    .map_err(|_| E::custom(format!("integer {v} out of range")))
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                Ok(StringOrInt::String(v.to_string()))
            }
            fn visit_string<E: de::Error>(self, v: String) -> Result<Self::Value, E> {
                Ok(StringOrInt::String(v))
            }
        }
        deserializer.deserialize_any(Visitor)
    }
}

/// Deserializes an optional boolean accepting native TOML booleans (`true`/`false`)
/// as well as backward-compatible quoted strings (`"true"`, `"false"`, or `""` for unset).
fn deserialize_opt_lenient_bool<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<bool>, D::Error> {
    struct Visitor;
    impl<'de> de::Visitor<'de> for Visitor {
        type Value = Option<bool>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a boolean (true or false)")
        }
        fn visit_bool<E: de::Error>(self, v: bool) -> Result<Self::Value, E> {
            Ok(Some(v))
        }
        fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
            match v {
                "true" => Ok(Some(true)),
                "false" => Ok(Some(false)),
                "" => Ok(None),
                other => Err(E::custom(format!(
                    "expected boolean (true or false), got {other:?}"
                ))),
            }
        }
        fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
    }
    deserializer.deserialize_any(Visitor)
}

/// Deserializes an optional `f64` accepting native TOML integers/floats as well
/// as backward-compatible quoted numeric strings (`"40"`, `"40.5"`, or `""` for unset).
fn deserialize_opt_lenient_f64<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<f64>, D::Error> {
    struct Visitor;
    impl<'de> de::Visitor<'de> for Visitor {
        type Value = Option<f64>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a number or numeric string")
        }
        fn visit_f64<E: de::Error>(self, v: f64) -> Result<Self::Value, E> {
            Ok(Some(v))
        }
        fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
            Ok(Some(v as f64))
        }
        fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
            Ok(Some(v as f64))
        }
        fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
            let trimmed = v.trim();
            if trimmed.is_empty() {
                return Ok(None);
            }
            trimmed
                .parse::<f64>()
                .map(Some)
                .map_err(|_| E::custom(format!("expected a positive number of KB, got {v:?}")))
        }
        fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
    }
    deserializer.deserialize_any(Visitor)
}

/// Deserializes an optional version string accepting native strings as well as
/// backward-compatible numeric TOML values (`18` -> `"18"`, `14.0` -> `"14.0"`).
fn deserialize_opt_string_or_number<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<String>, D::Error> {
    struct Visitor;
    impl<'de> de::Visitor<'de> for Visitor {
        type Value = Option<String>;
        fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str("a version string or number")
        }
        fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
            Ok(Some(v.to_string()))
        }
        fn visit_string<E: de::Error>(self, v: String) -> Result<Self::Value, E> {
            Ok(Some(v))
        }
        fn visit_i64<E: de::Error>(self, v: i64) -> Result<Self::Value, E> {
            Ok(Some(v.to_string()))
        }
        fn visit_u64<E: de::Error>(self, v: u64) -> Result<Self::Value, E> {
            Ok(Some(v.to_string()))
        }
        fn visit_f64<E: de::Error>(self, v: f64) -> Result<Self::Value, E> {
            let s = if v.is_finite() && v >= 0.0 && v.fract() == 0.0 {
                format!("{v:.1}")
            } else {
                v.to_string()
            };
            Ok(Some(s))
        }
        fn visit_none<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
        fn visit_unit<E: de::Error>(self) -> Result<Self::Value, E> {
            Ok(None)
        }
    }
    deserializer.deserialize_any(Visitor)
}

struct StringOrVec(Vec<String>);

impl<'de> Deserialize<'de> for StringOrVec {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Visitor;
        impl<'de> de::Visitor<'de> for Visitor {
            type Value = StringOrVec;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a string or an array of strings")
            }
            fn visit_str<E: de::Error>(self, v: &str) -> Result<Self::Value, E> {
                if v.is_empty() {
                    Ok(StringOrVec(Vec::new()))
                } else {
                    Ok(StringOrVec(vec![v.to_string()]))
                }
            }
            fn visit_string<E: de::Error>(self, v: String) -> Result<Self::Value, E> {
                if v.is_empty() {
                    Ok(StringOrVec(Vec::new()))
                } else {
                    Ok(StringOrVec(vec![v]))
                }
            }
            fn visit_seq<A: de::SeqAccess<'de>>(self, mut seq: A) -> Result<Self::Value, A::Error> {
                let mut items = Vec::new();
                while let Some(elem) = seq.next_element::<String>()? {
                    items.push(elem);
                }
                Ok(StringOrVec(items))
            }
        }
        deserializer.deserialize_any(Visitor)
    }
}

fn deserialize_opt_string_or_vec<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<Vec<String>>, D::Error> {
    Option::<StringOrVec>::deserialize(deserializer).map(|opt| opt.map(|v| v.0))
}

fn deserialize_opt_map_string_or_vec<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<BTreeMap<String, Vec<String>>>, D::Error> {
    Option::<BTreeMap<String, StringOrVec>>::deserialize(deserializer)
        .map(|opt| opt.map(|m| m.into_iter().map(|(k, v)| (k, v.0)).collect()))
}

/// Typed representation of a resolved `Prism.toml` (with top-level `[flavor.*]`
/// stripped). Uses `deny_unknown_fields` on every table so typos fail fast.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub app: Option<AppManifest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub android: Option<AndroidManifest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linux: Option<LinuxManifest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub windows: Option<WindowsManifest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub permissions: Option<BTreeMap<String, String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub privacy: Option<PrivacyManifest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub push: Option<PushManifest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub store: Option<StoreManifest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub updates: Option<crate::ota::Settings>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ios: Option<IosManifest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub macos: Option<ApplePlatformManifest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tvos: Option<ApplePlatformManifest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub watchos: Option<ApplePlatformManifest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub visionos: Option<ApplePlatformManifest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub network: Option<NetworkManifest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub web: Option<WebManifest>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub env: Option<BTreeMap<String, String>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AppManifest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub icon: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub build: Option<StringOrInt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_lenient_bool"
    )]
    pub uses_encryption: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub locales: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_string_or_vec"
    )]
    pub orientations: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub default_store_flavor: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AndroidManifest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub version_code: Option<StringOrInt>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub track: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LinuxManifest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maintainer: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WindowsManifest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub publisher: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub package_publisher: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PrivacyManifest {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_lenient_bool"
    )]
    pub tracking: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_string_or_vec"
    )]
    pub tracking_domains: Option<Vec<String>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub manifest: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_map_string_or_vec"
    )]
    pub apis: Option<BTreeMap<String, Vec<String>>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_map_string_or_vec"
    )]
    pub collected: Option<BTreeMap<String, Vec<String>>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PushManifest {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_lenient_bool"
    )]
    pub enabled: Option<bool>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub apns_environment: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub google_services: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub vapid_public_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wns_remote_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wns_app_id: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoreManifest {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_lenient_bool"
    )]
    pub enabled: Option<bool>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct IosManifest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub team: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub simulator: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub device: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_lenient_bool"
    )]
    pub icloud: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_lenient_bool"
    )]
    pub sign_in_with_apple: Option<bool>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_string_or_vec"
    )]
    pub associated_domains: Option<Vec<String>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_string_or_number"
    )]
    pub deployment_target: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ApplePlatformManifest {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bundle_id: Option<String>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_string_or_number"
    )]
    pub deployment_target: Option<String>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NetworkManifest {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_string_or_vec"
    )]
    pub allow_http: Option<Vec<String>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_string_or_vec"
    )]
    pub allow_http_dev: Option<Vec<String>>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WebManifest {
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_string_or_vec"
    )]
    pub islands: Option<Vec<String>>,
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "deserialize_opt_lenient_f64"
    )]
    pub island_budget_kb: Option<f64>,
}

pub struct Project {
    /// Directory holding Prism.toml (or Cargo.toml).
    pub root: PathBuf,
    pub package: String,
    pub name: String,
    pub bundle_id: String,
    /// Optional per-platform `bundle_id` overrides (`[ios]`, `[macos]`,
    /// `[android]` or `[android] package`, `[linux]`, `[windows]`, `[tvos]`,
    /// `[watchos]`, `[visionos]`).
    pub bundle_ids: PlatformBundleIds,
    pub version: String,
    pub icon: Option<PathBuf>,
    /// `[app] build`: CFBundleVersion and the default Android versionCode.
    pub build: Option<String>,
    /// `[android] version_code` (default: `build`).
    pub version_code: Option<String>,
    /// `[android] track`: the Play track `prism publish android` releases to.
    pub play_track: Option<String>,
    /// `[app] category`: LSApplicationCategoryType (`public.app-category.…`).
    pub category: Option<String>,
    /// `[app] uses_encryption`: false declares export compliance up front.
    pub uses_encryption: Option<bool>,
    /// `[app] description`: one line, for Linux packages.
    pub description: Option<String>,
    /// `[app] orientations` (#310): the orientations of iPhones and Android
    /// devices, empty for every one.
    pub orientations: Vec<Orientation>,
    /// `[linux] maintainer`: the .deb Maintainer field.
    pub maintainer: Option<String>,
    /// `[windows] publisher`: the executable's `CompanyName`.
    pub publisher: Option<String>,
    /// `[windows] package_publisher`: an MSIX's `Publisher`, a certificate
    /// subject (`CN=Example Ltd, O=Example Ltd, C=FR`).
    pub package_publisher: Option<String>,
    /// `[permissions]`: why the app asks (Info.plist usage descriptions),
    /// names checked against [`crate::privacy::PERMISSIONS`].
    pub permissions: Vec<(String, String)>,
    /// `[privacy]`: the app's part of its App Store privacy manifest.
    pub privacy: crate::privacy::Privacy,
    /// The key of the app's `prismsdk` dependency in its Cargo.toml
    /// (`prism` for `prism = { package = "prismsdk", … }`), when it has one:
    /// `prism` turns on the features `[permissions]` need through it.
    pub prism_dependency: Option<String>,
    /// Languages with a catalog in `locales/` (`[app] locales` to move it).
    pub languages: Vec<String>,
    pub team: Option<String>,
    pub simulator: Option<String>,
    pub device: Option<String>,
    /// `[ios] icloud = true`: iCloud key-value storage.
    pub icloud: bool,
    /// `[ios] sign_in_with_apple = true`: the Sign in with Apple entitlement.
    pub apple_sign_in: bool,
    /// `[ios] associated_domains`: the `com.apple.developer.associated-domains`
    /// entitlement (`webcredentials:` for passkeys, `applinks:` for
    /// universal links), checked (#191).
    pub associated_domains: Vec<String>,
    /// `[push] enabled = true`: the APNs environment (`development` unless
    /// `apns_environment = "production"`).
    pub push: Option<String>,
    /// `[store] enabled = true`: in-app purchases through the platform's
    /// store; Android builds bundle Google Play Billing (#306).
    pub store: bool,
    /// `[push] google_services`: Firebase's `google-services.json` (FCM on Android).
    pub google_services: Option<PathBuf>,
    /// `[push] vapid_public_key`: the web app's VAPID key.
    pub vapid_public_key: Option<String>,
    /// `[push] wns_remote_id`: Windows push (WNS, packaged apps): the
    /// Microsoft Entra app registration's object id, the remote id of
    /// `PushNotificationManager::CreateChannelAsync`.
    pub wns_remote_id: Option<String>,
    /// `[push] wns_app_id`: the same registration's application (client)
    /// id, the COM class WNS starts the app with.
    pub wns_app_id: Option<String>,
    /// Cargo's target directory (the workspace's).
    pub target_dir: PathBuf,
    /// The Cargo workspace (watched by `prism dev`).
    pub workspace_root: PathBuf,
    /// Deployment targets for every `cargo` the CLI runs, as
    /// `(environment variable, version)`: `deployment_target` of `[ios]`,
    /// `[tvos]`, `[watchos]`, `[visionos]` and `[macos]`, else Prism's defaults.
    pub deployment_targets: Vec<(&'static str, String)>,

    // --- Islands: WASM Web Components for the web ---
    /// `[web] islands`: the island crates' directories.
    pub islands: Vec<PathBuf>,
    /// `[web] island_budget_kb`: the gzip budget of each island.
    pub island_budget_kb: f64,

    /// `[network] allow_http`: hosts (and their subdomains) the app may
    /// reach over plain HTTP: App Transport Security exceptions on Apple
    /// platforms, cleartext traffic on Android (#152).
    pub http_hosts: Vec<String>,
    /// `[network] allow_http_dev`: the same, for development builds only
    /// (`prism run` / `dev` without `--release`): release builds and
    /// store uploads leave them out (#187).
    pub http_hosts_dev: Vec<String>,

    // --- Build flavors & compile-time [env] ---
    /// Active flavor name, if any.
    pub flavor: Option<String>,
    /// Sorted list of flavors declared under `[flavor.*]` in `Prism.toml`.
    pub available_flavors: Vec<String>,
    /// Resolved compile-time environment variables (`[env]` merged with `[flavor.<name>.env]`).
    pub env: BTreeMap<String, String>,
    /// Resolved, validated merged manifest (without `[flavor.*]` or `default_store_flavor`)
    /// for `prism config`.
    pub resolved_manifest: Manifest,
    /// Non-blocking configuration warnings detected while resolving flavors
    /// (for example, when a flavor overrides `[app] bundle_id` while inheriting
    /// a base per-platform `bundle_id` / `[android] package`).
    pub config_warnings: Vec<String>,
}

impl Project {
    /// The plain-HTTP hosts of a build: `allow_http`, plus
    /// `allow_http_dev` unless it is a release build (#187).
    pub fn http_hosts_for(&self, release: bool) -> Vec<String> {
        let mut hosts = self.http_hosts.clone();
        if !release {
            for h in &self.http_hosts_dev {
                if !hosts.contains(h) {
                    hosts.push(h.clone());
                }
            }
        }
        hosts
    }

    /// Output directory for a platform's bundled artifacts and generated manifests.
    /// Flavored builds are isolated under `target/<os>/flavors/<flavor>` so
    /// switching flavors never reuses stale manifests or packages.
    pub fn platform_out_dir(&self, os: &str) -> PathBuf {
        let base = self.target_dir.join(os);
        match &self.flavor {
            Some(flavor) => base.join("flavors").join(flavor),
            None => base,
        }
    }

    /// Renders the resolved, validated merged manifest as TOML (for `prism config`).
    pub fn resolved_toml(&self) -> Result<String, String> {
        toml::to_string_pretty(&self.resolved_manifest)
            .map_err(|e| format!("failed to serialize resolved config: {e}"))
    }

    /// Whether the startup flavor/env banner should be printed. Zero-flavor,
    /// zero-`[env]` normal runs stay quiet; store/publish builds or projects
    /// using flavors or `[env]` print the summary banner.
    pub fn should_announce(&self, is_store_or_publish: bool) -> bool {
        is_store_or_publish
            || self.flavor.is_some()
            || !self.available_flavors.is_empty()
            || !self.env.is_empty()
    }

    /// Compact startup summary banner showing active flavor (if any), effective
    /// `bundle_id` for `target`, active push `apns_environment` (if push is
    /// enabled), and active `[env]` key names.
    pub fn startup_banner(&self, target: Target) -> String {
        let mut parts = Vec::new();
        if let Some(flavor) = &self.flavor {
            parts.push(format!("flavor={flavor}"));
        }
        parts.push(format!("bundle_id={}", self.bundle_id_for(target)));
        if let Some(apns) = &self.push {
            parts.push(format!("apns_environment={apns}"));
        }
        if !self.env.is_empty() {
            let keys: Vec<&str> = self.env.keys().map(String::as_str).collect();
            parts.push(format!("env=[{}]", keys.join(", ")));
        }
        format!("prism: {}", parts.join(" "))
    }

    /// Applies resolved `[env]` and `PRISM_FLAVOR` to a Cargo/rustc or bundler
    /// child command. Always unsets `PRISM_FLAVOR` when no flavor is active so
    /// `option_env!("PRISM_FLAVOR")` evaluates to `None`.
    pub fn apply_compile_env(&self, cmd: &mut Command) {
        for (k, v) in &self.env {
            cmd.env(k, v);
        }
        match &self.flavor {
            Some(flavor) => {
                cmd.env("PRISM_FLAVOR", flavor);
            }
            None => {
                cmd.env_remove("PRISM_FLAVOR");
            }
        }
    }

    /// Resolved `[env]` plus `PRISM_FLAVOR` (when active) as key/value pairs for
    /// container environments (`docker run -e`).
    pub fn compile_env_pairs(&self) -> Vec<(String, String)> {
        let mut pairs: Vec<(String, String)> = self
            .env
            .iter()
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        if let Some(flavor) = &self.flavor {
            pairs.push(("PRISM_FLAVOR".into(), flavor.clone()));
        }
        pairs
    }

    /// Non-blocking warnings for `[env]`: shell variable shadowing and keys
    /// whose names look like secrets.
    pub fn env_warnings(&self) -> Vec<String> {
        env_warnings(&self.env, |k| std::env::var(k).ok())
    }

    /// Semantic safety checks for `--store` / `publish` (and `build android --aab`).
    ///
    /// When `Prism.toml` defines no `[flavor.*]` tables, existing single-config
    /// projects continue working unchanged (emitting only a warning if Apple
    /// store builds have `apns_environment = "development"`).
    /// When flavors are defined, mismatched store config is a hard error.
    pub fn check_store_safety(&self, target: Target, direct: bool) -> Result<Vec<String>, String> {
        let is_apple_store = matches!(
            target,
            Target::Ios | Target::Tvos | Target::Watchos | Target::Visionos
        ) || (target == Target::Macos && !direct);

        if self.available_flavors.is_empty() {
            let mut warnings = Vec::new();
            if is_apple_store && self.push.as_deref() == Some("development") {
                warnings.push(
                    "[push] apns_environment is \"development\" for a store build; set apns_environment = \"production\" or define a [flavor.prod] before uploading to App Store Connect".into(),
                );
            }
            return Ok(warnings);
        }

        let flavor_label = self
            .flavor
            .as_deref()
            .map(|f| format!(" (flavor {f:?})"))
            .unwrap_or_default();

        if is_apple_store && self.push.as_deref() == Some("development") {
            return Err(format!(
                "store build for {} cannot ship with [push] apns_environment = \"development\"{flavor_label}; set push.apns_environment = \"production\"",
                crate::os_name(target),
            ));
        }

        if !self.http_hosts_dev.is_empty() {
            return Err(format!(
                "store build cannot ship with non-empty [network] allow_http_dev ({}){flavor_label}; clear it with network.allow_http_dev = []",
                self.http_hosts_dev.join(", "),
            ));
        }

        Ok(Vec::new())
    }
}

/// Pure warning checker for `[env]` keys: warns if a key shadows an ambient
/// shell variable or looks like a secret (never includes values).
pub fn env_warnings(
    env: &BTreeMap<String, String>,
    ambient: impl Fn(&str) -> Option<String>,
) -> Vec<String> {
    let mut warnings = Vec::new();
    for key in env.keys() {
        if ambient(key).is_some() {
            warnings.push(format!(
                "[env] key {key} overrides existing environment variable from shell"
            ));
        }
        if looks_like_secret_key(key) {
            warnings.push(format!(
                "[env] key {key} looks like a secret: [env] is compiled into the binary and is for public build config only (never signing keys or private secrets)"
            ));
        }
    }
    warnings
}

fn looks_like_secret_key(key: &str) -> bool {
    let upper = key.to_ascii_uppercase();
    [
        "SECRET",
        "PRIVATE_KEY",
        "PASSWORD",
        "PASSWD",
        "TOKEN",
        "API_KEY",
    ]
    .iter()
    .any(|needle| upper.contains(needle))
}

/// Recursively merges two TOML tables (`base` <- `overlay`).
/// Nested tables merge key-by-key; scalars and arrays replace.
pub(crate) fn merge_tables(base: &toml::Table, overlay: &toml::Table) -> toml::Table {
    let mut merged = base.clone();
    for (k, v) in overlay {
        match (merged.get_mut(k), v) {
            (Some(toml::Value::Table(base_sub)), toml::Value::Table(over_sub)) => {
                *base_sub = merge_tables(base_sub, over_sub);
            }
            _ => {
                merged.insert(k.clone(), v.clone());
            }
        }
    }
    merged
}

struct RawPrismToml {
    base: toml::Table,
    flavors: BTreeMap<String, toml::Table>,
}

/// Parses `Prism.toml` into its base table and `[flavor.<name>]` tables,
/// validating flavor names and rejecting nested `[flavor.<name>.flavor]`.
fn parse_raw_prism_toml(source: &str) -> Result<RawPrismToml, String> {
    let mut root: toml::Table = toml::from_str(source).map_err(|e| format!("Prism.toml: {e}"))?;
    let mut flavors = BTreeMap::new();
    if let Some(flavor_val) = root.remove("flavor") {
        let toml::Value::Table(flavor_table) = flavor_val else {
            return Err(
                "Prism.toml [flavor]: expected a table of named flavors (for example [flavor.prod])"
                    .into(),
            );
        };
        for (name, val) in flavor_table {
            validate_flavor_name(&name)?;
            let toml::Value::Table(table) = val else {
                return Err(format!("Prism.toml [flavor.{name}]: expected a table"));
            };
            if table.contains_key("flavor") {
                return Err(format!(
                    "Prism.toml [flavor.{name}]: nested [flavor.{name}.flavor] is not allowed"
                ));
            }
            if let Some(toml::Value::Table(app)) = table.get("app")
                && app.contains_key("default_store_flavor")
            {
                return Err(format!(
                    "Prism.toml [flavor.{name}.app]: default_store_flavor can only be set in the top-level [app] table"
                ));
            }
            flavors.insert(name, table);
        }
    }
    Ok(RawPrismToml {
        base: root,
        flavors,
    })
}

fn validate_flavor_name(name: &str) -> Result<(), String> {
    let first_ok = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit();
    let rest_ok = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-';
    match name.as_bytes() {
        [first, rest @ ..] if first_ok(*first) && rest.iter().all(|b| rest_ok(*b)) => Ok(()),
        _ => Err(format!(
            "Prism.toml [flavor.{name}]: flavor name must start with a lowercase letter or digit and use only lowercase letters, digits, _ and -"
        )),
    }
}

fn deserialize_manifest(table: &toml::Table, context: &str) -> Result<Manifest, String> {
    toml::Value::Table(table.clone())
        .try_into::<Manifest>()
        .map_err(|e| format!("{context}: {e}"))
}

/// Resolves which flavor (if any) is active given CLI flag, `PRISM_FLAVOR`,
/// `[app] default_store_flavor`, declared flavors, and `FlavorMode`.
pub fn resolve_flavor_name(
    cli_flavor: Option<&str>,
    env_flavor: Option<&str>,
    default_store_flavor: Option<&str>,
    available_flavors: &[String],
    mode: FlavorMode,
) -> Result<Option<String>, String> {
    let explicit = match cli_flavor {
        Some("") => return Err("--flavor requires a flavor name".into()),
        Some(f) => Some(f.to_string()),
        None => env_flavor.filter(|f| !f.is_empty()).map(str::to_string),
    };

    let selected = match explicit {
        Some(f) => Some(f),
        None if mode == FlavorMode::Store && !available_flavors.is_empty() => {
            if let Some(default) = default_store_flavor.filter(|f| !f.is_empty()) {
                Some(default.to_string())
            } else {
                return Err(format!(
                    "store/publish build requires a flavor when Prism.toml defines [flavor.*] (available flavors: {}); pass --flavor <name>, set PRISM_FLAVOR, or set [app] default_store_flavor",
                    available_flavors.join(", ")
                ));
            }
        }
        None => None,
    };

    if let Some(name) = &selected
        && !available_flavors.iter().any(|f| f == name)
    {
        if available_flavors.is_empty() {
            return Err(format!(
                "unknown flavor {name:?}: no [flavor.*] tables are defined in Prism.toml"
            ));
        }
        return Err(format!(
            "unknown flavor {name:?} (available flavors: {})",
            available_flavors.join(", ")
        ));
    }

    Ok(selected)
}

/// The `Prism.toml` section of each deployment-target variable.
const DEPLOYMENT_SECTIONS: [(&str, &str); 5] = [
    ("ios", "IPHONEOS_DEPLOYMENT_TARGET"),
    ("tvos", "TVOS_DEPLOYMENT_TARGET"),
    ("watchos", "WATCHOS_DEPLOYMENT_TARGET"),
    ("visionos", "XROS_DEPLOYMENT_TARGET"),
    ("macos", "MACOSX_DEPLOYMENT_TARGET"),
];

/// `deployment_target` of each platform section, else Prism's default
/// (`prism_apple_build::DEPLOYMENT_TARGETS`).
fn deployment_targets(
    get: impl Fn(&str) -> Option<String>,
) -> Result<Vec<(&'static str, String)>, String> {
    prism_apple_build::DEPLOYMENT_TARGETS
        .iter()
        .map(|&(var, default)| {
            let section = DEPLOYMENT_SECTIONS
                .iter()
                .find(|(_, v)| *v == var)
                .map_or("ios", |(s, _)| *s);
            let Some(version) = get(&format!("{section}.deployment_target")) else {
                return Ok((var, default.to_string()));
            };
            let valid = !version.is_empty()
                && version.split('.').count() <= 3
                && version
                    .split('.')
                    .all(|p| !p.is_empty() && p.chars().all(|c| c.is_ascii_digit()));
            if valid {
                Ok((var, version))
            } else {
                Err(format!(
                    "Prism.toml [{section}] deployment_target: a version like \"{default}\", not {version:?}"
                ))
            }
        })
        .collect()
}

/// A minimal TOML reader for `[section]` and `key = "value"` lines.
/// Kept for simple `Cargo.toml` lookups and existing unit tests.
pub(crate) fn parse(source: &str) -> HashMap<String, String> {
    let mut out = HashMap::new();
    let mut section = String::new();
    for line in source.lines() {
        let line = strip_comment(line).trim();
        if line.is_empty() {
            continue;
        }
        if let Some(s) = line.strip_prefix('[').and_then(|l| l.strip_suffix(']')) {
            section = s.trim().to_string();
        } else if let Some((k, v)) = line.split_once('=') {
            let v = v.trim();
            // "basic" or 'literal' strings; anything else as written.
            let v = ['"', '\'']
                .iter()
                .find_map(|q| v.strip_prefix(*q)?.strip_suffix(*q))
                .unwrap_or(v);
            out.insert(format!("{section}.{}", k.trim()), v.to_string());
        }
    }
    out
}

/// `[push] <key>`: a GUID (`7edfab6c-25ae-4678-b406-d1848f97919a`), lower
/// case.
fn guid(key: &str, v: String) -> Result<String, String> {
    if crate::msix::is_guid(&v) {
        Ok(v.to_ascii_lowercase())
    } else {
        Err(format!(
            "Prism.toml [push] {key}: {v:?} is not a GUID (xxxxxxxx-xxxx-xxxx-xxxx-xxxxxxxxxxxx)"
        ))
    }
}

/// The line up to a `#` that is not inside a quoted string.
fn strip_comment(line: &str) -> &str {
    let mut quote = None;
    for (i, c) in line.char_indices() {
        match (c, quote) {
            ('"' | '\'', None) => quote = Some(c),
            (c, Some(q)) if c == q => quote = None,
            ('#', None) => return &line[..i],
            _ => {}
        }
    }
    line
}

fn validate_env_key(key: &str) -> Result<(), String> {
    let valid = match key.as_bytes() {
        [first, rest @ ..] => {
            (first.is_ascii_alphabetic() || *first == b'_')
                && rest.iter().all(|b| b.is_ascii_alphanumeric() || *b == b'_')
        }
        [] => false,
    };
    if !valid {
        return Err(format!(
            "Prism.toml [env] {key:?}: environment variable names must start with a letter or _ and contain only letters, digits and _"
        ));
    }
    let upper = key.to_ascii_uppercase();
    if upper == "PRISM_FLAVOR" {
        return Err(
            "Prism.toml [env]: PRISM_FLAVOR is set automatically from the active flavor and cannot be set in [env]"
                .into(),
        );
    }
    if upper.starts_with("PRISM_")
        || upper.starts_with("CARGO_")
        || upper == "RUSTFLAGS"
        || upper.starts_with("RUSTC")
        || upper == "PATH"
    {
        return Err(format!(
            "Prism.toml [env] {key:?}: reserved environment variable name (PRISM_*, CARGO_*, RUSTFLAGS, RUSTC*, and PATH cannot be set in [env])"
        ));
    }
    Ok(())
}

fn validate_apns_environment(raw: &str) -> Result<String, String> {
    match raw {
        "development" | "production" => Ok(raw.to_string()),
        _ => Err(format!(
            "Prism.toml [push] apns_environment: \"development\" or \"production\", not {raw:?}"
        )),
    }
}

struct CargoPackageInfo {
    name: Option<String>,
    version: Option<String>,
}

fn read_cargo_package(root: &Path) -> CargoPackageInfo {
    let Ok(source) = std::fs::read_to_string(root.join("Cargo.toml")) else {
        return CargoPackageInfo {
            name: None,
            version: None,
        };
    };
    let Ok(table) = toml::from_str::<toml::Table>(&source) else {
        let flat = parse(&source);
        return CargoPackageInfo {
            name: flat.get("package.name").cloned(),
            version: flat
                .get("package.version")
                .filter(|v| !v.contains("workspace"))
                .cloned(),
        };
    };
    let pkg = table.get("package").and_then(|v| v.as_table());
    let name = pkg
        .and_then(|p| p.get("name"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    let version = pkg
        .and_then(|p| p.get("version"))
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(str::to_string);
    CargoPackageInfo { name, version }
}

struct ValidatedFields {
    package: String,
    name: String,
    bundle_id: String,
    bundle_ids: PlatformBundleIds,
    version: String,
    icon: Option<PathBuf>,
    build: Option<String>,
    version_code: Option<String>,
    play_track: Option<String>,
    category: Option<String>,
    uses_encryption: Option<bool>,
    description: Option<String>,
    orientations: Vec<Orientation>,
    maintainer: Option<String>,
    publisher: Option<String>,
    package_publisher: Option<String>,
    permissions: Vec<(String, String)>,
    privacy: crate::privacy::Privacy,
    languages: Vec<String>,
    team: Option<String>,
    simulator: Option<String>,
    device: Option<String>,
    icloud: bool,
    apple_sign_in: bool,
    associated_domains: Vec<String>,
    push: Option<String>,
    store: bool,
    google_services: Option<PathBuf>,
    vapid_public_key: Option<String>,
    wns_remote_id: Option<String>,
    wns_app_id: Option<String>,
    deployment_targets: Vec<(&'static str, String)>,
    islands: Vec<PathBuf>,
    island_budget_kb: f64,
    http_hosts: Vec<String>,
    http_hosts_dev: Vec<String>,
    env: BTreeMap<String, String>,
}

fn non_empty(opt: &Option<String>) -> Option<String> {
    opt.as_deref().filter(|s| !s.is_empty()).map(str::to_string)
}

/// Validates a merged `Manifest` and computes all derived platform defaults.
fn validate_manifest(
    manifest: &Manifest,
    root: &Path,
    cargo: &CargoPackageInfo,
) -> Result<ValidatedFields, String> {
    let app = manifest.app.as_ref();
    let android = manifest.android.as_ref();
    let linux = manifest.linux.as_ref();
    let windows = manifest.windows.as_ref();
    let push_cfg = manifest.push.as_ref();
    let store_cfg = manifest.store.as_ref();
    let ios = manifest.ios.as_ref();
    let network = manifest.network.as_ref();
    let web = manifest.web.as_ref();
    if let Some(settings) = &manifest.updates {
        settings.validate()?;
    }

    let package = app
        .and_then(|a| non_empty(&a.package))
        .or_else(|| cargo.name.clone())
        .ok_or("set [app] package in Prism.toml (no [package] in Cargo.toml)")?;
    let package = package_name(package)?;
    let name = app.and_then(|a| non_empty(&a.name)).unwrap_or_else(|| {
        let mut c = package.chars();
        c.next()
            .map(|f| f.to_uppercase().collect::<String>() + c.as_str())
            .unwrap_or_default()
    });

    let dep_targets = deployment_targets(|key| match key {
        "ios.deployment_target" => ios.and_then(|s| non_empty(&s.deployment_target)),
        "macos.deployment_target" => manifest
            .macos
            .as_ref()
            .and_then(|s| non_empty(&s.deployment_target)),
        "tvos.deployment_target" => manifest
            .tvos
            .as_ref()
            .and_then(|s| non_empty(&s.deployment_target)),
        "watchos.deployment_target" => manifest
            .watchos
            .as_ref()
            .and_then(|s| non_empty(&s.deployment_target)),
        "visionos.deployment_target" => manifest
            .visionos
            .as_ref()
            .and_then(|s| non_empty(&s.deployment_target)),
        _ => None,
    })?;

    let permissions = {
        let mut p: Vec<(String, String)> = manifest
            .permissions
            .iter()
            .flatten()
            .filter(|(_, v)| !v.is_empty())
            .map(|(k, v)| crate::privacy::permission(k).map(|k| (k, v.clone())))
            .collect::<Result<_, _>>()?;
        p.sort();
        p
    };
    let privacy = crate::privacy::Privacy::from_manifest(
        manifest.privacy.as_ref(),
        root,
        permissions.iter().any(|(k, _)| k == "tracking"),
    )?;

    let bundle_id_val = bundle_id(
        "app",
        app.and_then(|a| non_empty(&a.bundle_id))
            .unwrap_or_else(|| format!("dev.prism.{}", package.replace('_', "-"))),
    )?;
    let android_bundle_id = match (
        android.and_then(|a| non_empty(&a.bundle_id)),
        android.and_then(|a| non_empty(&a.package)),
    ) {
        (Some(_), Some(_)) => {
            return Err(
                "Prism.toml [android]: set either `bundle_id` or `package`, not both".into(),
            );
        }
        (Some(raw), None) => Some(android_package("[android] bundle_id", raw)?),
        (None, Some(raw)) => Some(android_package("[android] package", raw)?),
        (None, None) => None,
    };
    let bundle_ids = PlatformBundleIds {
        ios: ios
            .and_then(|s| non_empty(&s.bundle_id))
            .map(|v| bundle_id("ios", v))
            .transpose()?,
        macos: manifest
            .macos
            .as_ref()
            .and_then(|s| non_empty(&s.bundle_id))
            .map(|v| bundle_id("macos", v))
            .transpose()?,
        android: android_bundle_id,
        linux: linux
            .and_then(|s| non_empty(&s.bundle_id))
            .map(|v| bundle_id("linux", v))
            .transpose()?,
        windows: windows
            .and_then(|s| non_empty(&s.bundle_id))
            .map(|v| bundle_id("windows", v))
            .transpose()?,
        tvos: manifest
            .tvos
            .as_ref()
            .and_then(|s| non_empty(&s.bundle_id))
            .map(|v| bundle_id("tvos", v))
            .transpose()?,
        watchos: manifest
            .watchos
            .as_ref()
            .and_then(|s| non_empty(&s.bundle_id))
            .map(|v| bundle_id("watchos", v))
            .transpose()?,
        visionos: manifest
            .visionos
            .as_ref()
            .and_then(|s| non_empty(&s.bundle_id))
            .map(|v| bundle_id("visionos", v))
            .transpose()?,
    };
    let version = app
        .and_then(|a| non_empty(&a.version))
        .or_else(|| cargo.version.clone())
        .unwrap_or_else(|| "0.1.0".into());
    let build = app.and_then(|a| a.build.as_ref().and_then(StringOrInt::as_non_empty_string));
    let version_code = android.and_then(|a| {
        a.version_code
            .as_ref()
            .and_then(StringOrInt::as_non_empty_string)
    });
    if let Some(vc) = &version_code {
        parse_version_code(vc)?;
    }

    let orientations = app
        .and_then(|a| a.orientations.as_ref())
        .into_iter()
        .flatten()
        .filter(|o| !o.trim().is_empty())
        .map(|o| Orientation::parse(o))
        .collect::<Result<Vec<_>, _>>()?
        .into_iter()
        .fold(Vec::new(), |mut all, o| {
            for o in o {
                if !all.contains(&o) {
                    all.push(o);
                }
            }
            all
        });

    let associated_domains = ios
        .and_then(|i| i.associated_domains.as_ref())
        .into_iter()
        .flatten()
        .filter(|d| !d.trim().is_empty())
        .map(|d| associated_domain(d))
        .collect::<Result<_, _>>()?;

    let explicit_apns = push_cfg
        .and_then(|p| non_empty(&p.apns_environment))
        .map(|v| validate_apns_environment(&v))
        .transpose()?;
    let push = match push_cfg.and_then(|p| p.enabled) {
        Some(true) => Some(explicit_apns.unwrap_or_else(|| "development".into())),
        _ => None,
    };

    let island_budget_kb = match web.and_then(|w| w.island_budget_kb) {
        Some(b) if b.is_finite() && b > 0. => b,
        Some(b) => {
            return Err(format!(
                "Prism.toml [web] island_budget_kb: a positive number of KB, not {b:?}"
            ));
        }
        None => crate::islands::DEFAULT_BUDGET_KB,
    };

    let http_hosts = network
        .and_then(|n| n.allow_http.as_ref())
        .into_iter()
        .flatten()
        .filter(|h| !h.trim().is_empty())
        .map(|h| http_host(h))
        .collect::<Result<_, _>>()?;
    let http_hosts_dev = network
        .and_then(|n| n.allow_http_dev.as_ref())
        .into_iter()
        .flatten()
        .filter(|h| !h.trim().is_empty())
        .map(|h| http_host(h))
        .collect::<Result<_, _>>()?;

    let env = manifest.env.clone().unwrap_or_default();
    for key in env.keys() {
        validate_env_key(key)?;
    }

    Ok(ValidatedFields {
        package,
        name,
        bundle_id: bundle_id_val,
        bundle_ids,
        version,
        icon: app
            .and_then(|a| non_empty(&a.icon))
            .map(|i| crate::resolve(root, &i)),
        build,
        version_code,
        play_track: android.and_then(|a| non_empty(&a.track)),
        category: app.and_then(|a| non_empty(&a.category)),
        uses_encryption: app.and_then(|a| a.uses_encryption),
        description: app.and_then(|a| non_empty(&a.description)),
        orientations,
        maintainer: linux.and_then(|l| non_empty(&l.maintainer)),
        publisher: windows.and_then(|w| non_empty(&w.publisher)),
        package_publisher: windows.and_then(|w| non_empty(&w.package_publisher)),
        permissions,
        privacy,
        languages: languages(&crate::resolve(
            root,
            &app.and_then(|a| non_empty(&a.locales))
                .unwrap_or_else(|| "locales".into()),
        )),
        team: ios.and_then(|i| non_empty(&i.team)),
        simulator: ios.and_then(|i| non_empty(&i.simulator)),
        device: ios.and_then(|i| non_empty(&i.device)),
        icloud: ios.and_then(|i| i.icloud).unwrap_or(false),
        apple_sign_in: ios.and_then(|i| i.sign_in_with_apple).unwrap_or(false),
        associated_domains,
        push,
        store: store_cfg.and_then(|s| s.enabled).unwrap_or(false),
        google_services: push_cfg
            .and_then(|p| non_empty(&p.google_services))
            .map(|g| crate::resolve(root, &g)),
        vapid_public_key: push_cfg.and_then(|p| non_empty(&p.vapid_public_key)),
        wns_remote_id: push_cfg
            .and_then(|p| non_empty(&p.wns_remote_id))
            .map(|v| guid("wns_remote_id", v))
            .transpose()?,
        wns_app_id: push_cfg
            .and_then(|p| non_empty(&p.wns_app_id))
            .map(|v| guid("wns_app_id", v))
            .transpose()?,
        deployment_targets: dep_targets,
        islands: web
            .and_then(|w| w.islands.as_ref())
            .into_iter()
            .flatten()
            .filter(|d| !d.trim().is_empty())
            .map(|d| crate::resolve(root, d))
            .collect(),
        island_budget_kb,
        http_hosts,
        http_hosts_dev,
        env,
    })
}

impl Project {
    /// Finds the project around the current directory, resolving flavor from
    /// `--flavor`, `PRISM_FLAVOR`, and (for store builds) `[app] default_store_flavor`.
    pub fn find_with_flavor(cli_flavor: Option<&str>, mode: FlavorMode) -> Result<Self, String> {
        let root = find_project_root()?;
        let env_flavor = std::env::var("PRISM_FLAVOR").ok();
        Self::load_with_options(&root, cli_flavor, env_flavor.as_deref(), mode)
    }

    /// Loads the project at `root` using base `Prism.toml` (no flavor selected).
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn load(root: &Path) -> Result<Self, String> {
        Self::load_with_options(root, None, None, FlavorMode::Normal)
    }

    /// Loads and validates the project at `root` (including every declared
    /// flavor) with explicit CLI and environment flavor inputs.
    pub fn load_with_options(
        root: &Path,
        cli_flavor: Option<&str>,
        env_flavor: Option<&str>,
        mode: FlavorMode,
    ) -> Result<Self, String> {
        let raw = match std::fs::read_to_string(root.join("Prism.toml")) {
            Ok(source) => parse_raw_prism_toml(&source)?,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => RawPrismToml {
                base: toml::Table::new(),
                flavors: BTreeMap::new(),
            },
            Err(e) => return Err(format!("Prism.toml: {e}")),
        };
        let cargo = read_cargo_package(root);

        let available_flavors: Vec<String> = raw.flavors.keys().cloned().collect();
        let base_manifest = deserialize_manifest(&raw.base, "Prism.toml")?;
        let default_store_flavor = base_manifest
            .app
            .as_ref()
            .and_then(|a| non_empty(&a.default_store_flavor));

        if let Some(dsf) = &default_store_flavor
            && !available_flavors.iter().any(|f| f == dsf)
        {
            if available_flavors.is_empty() {
                return Err(format!(
                    "Prism.toml [app] default_store_flavor: {dsf:?} does not match any flavor (no [flavor.*] tables are defined)"
                ));
            }
            return Err(format!(
                "Prism.toml [app] default_store_flavor: unknown flavor {dsf:?} (available flavors: {})",
                available_flavors.join(", ")
            ));
        }

        // Validate base manifest semantics and EVERY declared flavor on load so
        // typos or invalid values in unselected flavors fail fast.
        let base_fields = validate_manifest(&base_manifest, root, &cargo)?;
        let mut merged_flavors: BTreeMap<String, (Manifest, Manifest, ValidatedFields)> =
            BTreeMap::new();
        for (fname, ftable) in &raw.flavors {
            let flavor_only =
                deserialize_manifest(ftable, &format!("Prism.toml [flavor.{fname}]"))?;
            let merged_table = merge_tables(&raw.base, ftable);
            let merged_manifest =
                deserialize_manifest(&merged_table, &format!("Prism.toml [flavor.{fname}]"))?;
            let merged_fields = validate_manifest(&merged_manifest, root, &cargo)
                .map_err(|e| format!("[flavor.{fname}] {e}"))?;
            merged_flavors.insert(fname.clone(), (flavor_only, merged_manifest, merged_fields));
        }

        let selected_flavor = resolve_flavor_name(
            cli_flavor,
            env_flavor,
            default_store_flavor.as_deref(),
            &available_flavors,
            mode,
        )?;

        let (mut resolved_manifest, fields, config_warnings) = match &selected_flavor {
            Some(name) => {
                let (flavor_only, merged_manifest, merged_fields) = merged_flavors
                    .remove(name)
                    .expect("validated flavor must exist");
                let warnings = inherited_platform_bundle_id_warnings(
                    name,
                    &base_manifest,
                    &base_fields,
                    &flavor_only,
                    &merged_fields,
                );
                (merged_manifest, merged_fields, warnings)
            }
            None => (base_manifest, base_fields, Vec::new()),
        };
        if let Some(app) = resolved_manifest.app.as_mut() {
            app.default_store_flavor = None;
        }

        let (target_dir, workspace_root, prism_dependency) = cargo_dirs(root, &fields.package)?;

        Ok(Project {
            root: root.to_path_buf(),
            package: fields.package,
            name: fields.name,
            bundle_id: fields.bundle_id,
            bundle_ids: fields.bundle_ids,
            version: fields.version,
            icon: fields.icon,
            build: fields.build,
            version_code: fields.version_code,
            play_track: fields.play_track,
            category: fields.category,
            uses_encryption: fields.uses_encryption,
            description: fields.description,
            orientations: fields.orientations,
            maintainer: fields.maintainer,
            publisher: fields.publisher,
            package_publisher: fields.package_publisher,
            permissions: fields.permissions,
            privacy: fields.privacy,
            prism_dependency,
            languages: fields.languages,
            team: fields.team,
            simulator: fields.simulator,
            device: fields.device,
            icloud: fields.icloud,
            apple_sign_in: fields.apple_sign_in,
            associated_domains: fields.associated_domains,
            push: fields.push,
            store: fields.store,
            google_services: fields.google_services,
            vapid_public_key: fields.vapid_public_key,
            wns_remote_id: fields.wns_remote_id,
            wns_app_id: fields.wns_app_id,
            target_dir,
            workspace_root,
            deployment_targets: fields.deployment_targets,
            islands: fields.islands,
            island_budget_kb: fields.island_budget_kb,
            http_hosts: fields.http_hosts,
            http_hosts_dev: fields.http_hosts_dev,
            flavor: selected_flavor,
            available_flavors,
            env: fields.env,
            resolved_manifest,
            config_warnings,
        })
    }
}

/// Emits non-blocking warnings when a selected flavor changes `[app] bundle_id`
/// relative to the base manifest, while the base manifest sets a per-platform
/// `bundle_id` (or `[android] package`) that the flavor does not override.
fn inherited_platform_bundle_id_warnings(
    flavor_name: &str,
    base_manifest: &Manifest,
    base_fields: &ValidatedFields,
    flavor_only: &Manifest,
    merged_fields: &ValidatedFields,
) -> Vec<String> {
    if merged_fields.bundle_id == base_fields.bundle_id {
        return Vec::new();
    }

    let android_key = if base_manifest
        .android
        .as_ref()
        .and_then(|a| non_empty(&a.package))
        .is_some()
    {
        "[android] package"
    } else {
        "[android] bundle_id"
    };

    let checks: [(&str, Option<&str>, bool); 8] = [
        (
            "[ios] bundle_id",
            base_fields.bundle_ids.ios.as_deref(),
            flavor_only
                .ios
                .as_ref()
                .is_some_and(|m| m.bundle_id.is_some()),
        ),
        (
            "[macos] bundle_id",
            base_fields.bundle_ids.macos.as_deref(),
            flavor_only
                .macos
                .as_ref()
                .is_some_and(|m| m.bundle_id.is_some()),
        ),
        (
            android_key,
            base_fields.bundle_ids.android.as_deref(),
            flavor_only
                .android
                .as_ref()
                .is_some_and(|m| m.bundle_id.is_some() || m.package.is_some()),
        ),
        (
            "[linux] bundle_id",
            base_fields.bundle_ids.linux.as_deref(),
            flavor_only
                .linux
                .as_ref()
                .is_some_and(|m| m.bundle_id.is_some()),
        ),
        (
            "[windows] bundle_id",
            base_fields.bundle_ids.windows.as_deref(),
            flavor_only
                .windows
                .as_ref()
                .is_some_and(|m| m.bundle_id.is_some()),
        ),
        (
            "[tvos] bundle_id",
            base_fields.bundle_ids.tvos.as_deref(),
            flavor_only
                .tvos
                .as_ref()
                .is_some_and(|m| m.bundle_id.is_some()),
        ),
        (
            "[watchos] bundle_id",
            base_fields.bundle_ids.watchos.as_deref(),
            flavor_only
                .watchos
                .as_ref()
                .is_some_and(|m| m.bundle_id.is_some()),
        ),
        (
            "[visionos] bundle_id",
            base_fields.bundle_ids.visionos.as_deref(),
            flavor_only
                .visionos
                .as_ref()
                .is_some_and(|m| m.bundle_id.is_some()),
        ),
    ];

    let mut warnings = Vec::new();
    for (key_label, base_id, overridden_in_flavor) in checks {
        if let Some(inherited) = base_id
            && !overridden_in_flavor
        {
            warnings.push(format!(
                "flavor {flavor_name:?} overrides [app] bundle_id ({:?} -> {:?}), but {key_label} is not overridden and still inherits {inherited:?} from base Prism.toml",
                base_fields.bundle_id, merged_fields.bundle_id,
            ));
        }
    }
    warnings
}

fn find_project_root() -> Result<PathBuf, String> {
    let cwd = std::env::current_dir().map_err(|e| e.to_string())?;
    cwd.ancestors()
        .find(|d| d.join("Prism.toml").exists())
        .or_else(|| cwd.ancestors().find(|d| d.join("Cargo.toml").exists()))
        .ok_or_else(|| {
            "no Prism.toml or Cargo.toml here (create a project with `prism new`)".into()
        })
        .map(Path::to_path_buf)
}

/// An orientation of `[app] orientations` (#310).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Orientation {
    Portrait,
    PortraitUpsideDown,
    /// The device turned so its top is on the left (iOS's
    /// `UIInterfaceOrientationLandscapeRight`, Android's `landscape`).
    LandscapeRight,
    /// Its top on the right (`UIInterfaceOrientationLandscapeLeft`,
    /// Android's `reverseLandscape`).
    LandscapeLeft,
}

impl Orientation {
    /// `"portrait"`, `"portrait_upside_down"`, `"landscape_left"`,
    /// `"landscape_right"`, or `"landscape"` for both landscapes.
    fn parse(raw: &str) -> Result<Vec<Orientation>, String> {
        Ok(
            match raw.trim().to_ascii_lowercase().replace('-', "_").as_str() {
                "portrait" => vec![Orientation::Portrait],
                "portrait_upside_down" | "upside_down" => vec![Orientation::PortraitUpsideDown],
                "landscape" => vec![Orientation::LandscapeLeft, Orientation::LandscapeRight],
                "landscape_left" => vec![Orientation::LandscapeLeft],
                "landscape_right" => vec![Orientation::LandscapeRight],
                _ => {
                    return Err(format!(
                        "Prism.toml [app] orientations: {raw:?} is not an orientation (portrait, portrait_upside_down, landscape, landscape_left, landscape_right)"
                    ));
                }
            },
        )
    }

    /// Info.plist's name for it.
    pub fn ios(self) -> &'static str {
        match self {
            Orientation::Portrait => "UIInterfaceOrientationPortrait",
            Orientation::PortraitUpsideDown => "UIInterfaceOrientationPortraitUpsideDown",
            Orientation::LandscapeLeft => "UIInterfaceOrientationLandscapeLeft",
            Orientation::LandscapeRight => "UIInterfaceOrientationLandscapeRight",
        }
    }
}

impl Project {
    /// iPhone's `UISupportedInterfaceOrientations` (#310): `[app]
    /// orientations`, else portrait and both landscapes (iPhones without
    /// Face ID have no upside-down portrait).
    pub fn ios_orientations(&self) -> Vec<&'static str> {
        if self.orientations.is_empty() {
            return vec![
                Orientation::Portrait.ios(),
                Orientation::LandscapeLeft.ios(),
                Orientation::LandscapeRight.ios(),
            ];
        }
        self.orientations.iter().map(|o| o.ios()).collect()
    }

    /// The activity's `android:screenOrientation` (#310), `None` when the
    /// system decides (no `[app] orientations`, or portrait and landscape
    /// mixed without being all four). Following the user's rotation lock.
    pub fn android_screen_orientation(&self) -> Option<&'static str> {
        use Orientation::*;
        let has = |o| self.orientations.contains(&o);
        let portrait = [Portrait, PortraitUpsideDown].map(has);
        let landscape = [LandscapeRight, LandscapeLeft].map(has);
        Some(match (portrait, landscape) {
            ([true, true], [true, true]) => "fullUser",
            ([true, false], [false, false]) => "portrait",
            ([false, true], [false, false]) => "reversePortrait",
            ([true, true], [false, false]) => "userPortrait",
            ([false, false], [true, false]) => "landscape",
            ([false, false], [false, true]) => "reverseLandscape",
            ([false, false], [true, true]) => "userLandscape",
            _ => return None,
        })
    }
}

/// A host of `[network] allow_http`: a domain (`preview.localhost`,
/// `dev.example.com`) or an IP address, lower case, without a scheme, port
/// or path (they would not match).
fn http_host(raw: &str) -> Result<String, String> {
    let host = raw.trim().to_ascii_lowercase();
    let ok = !host.is_empty()
        && !host.starts_with(['.', '-'])
        && host
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
    if ok {
        Ok(host)
    } else {
        Err(format!(
            "Prism.toml [network] allow_http: {raw:?} is not a host name (no scheme, port or path: \"preview.localhost\")"
        ))
    }
}

/// The cargo package: it names the binary, its folders and the launchers
/// and scripts that run it, so letters, digits, `_` and `-` only (S23).
fn package_name(raw: String) -> Result<String, String> {
    let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_' || b == b'-';
    match raw.as_bytes() {
        [first, rest @ ..] if *first != b'-' && word(*first) && rest.iter().all(|b| word(*b)) => {
            Ok(raw)
        }
        _ => Err(format!(
            "Prism.toml [app] package: {raw:?} is not a cargo package name (letters, digits, _ and -)"
        )),
    }
}

/// The app's reverse-DNS ID (`com.example.app`): it names files and goes
/// into launchers, manifests, entitlements and desktop entries on every
/// platform, so dot-separated words of letters, digits, `_` and `-`, at
/// most 255 bytes (a D-Bus name) (S23).
fn bundle_id(section: &str, raw: String) -> Result<String, String> {
    let word = |w: &str| {
        !w.is_empty()
            && w.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    };
    if raw.len() <= 255 && raw.contains('.') && raw.split('.').all(word) {
        Ok(raw)
    } else {
        Err(format!(
            "Prism.toml [{section}] bundle_id: {raw:?} is not a reverse-DNS ID (dot-separated words of letters, digits, _ and -, like \"com.example.app\")"
        ))
    }
}

/// Maximum byte length of an Android applicationId (`aapt2` rejects 224 bytes;
/// 223 bytes succeeds).
const ANDROID_PACKAGE_MAX_LEN: usize = 223;

/// Java reserved keywords (50) and boolean/null literals (3) that `javac`
/// rejects as package segments in generated `R.java`.
const JAVA_KEYWORDS: &[&str] = &[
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
    "false",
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
    "null",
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
    "true",
    "try",
    "void",
    "volatile",
    "while",
];

/// The Android applicationId (`com.example.my_app`): at least two
/// dot-separated segments, each starting with an ASCII letter followed by
/// ASCII letters, digits or `_` (Android forbids `-` and leading digits),
/// no Java reserved keywords or boolean/null literals as segments, and at
/// most 223 bytes (S23).
fn android_package(key: &str, raw: String) -> Result<String, String> {
    let segment = |s: &str| {
        let mut bytes = s.bytes();
        bytes.next().is_some_and(|b| b.is_ascii_alphabetic())
            && bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
    };
    if raw.len() > ANDROID_PACKAGE_MAX_LEN || !raw.contains('.') || !raw.split('.').all(segment) {
        return Err(format!(
            "Prism.toml {key}: {raw:?} is not an Android package name (dot-separated segments starting with a letter, of letters, digits and _, at most {ANDROID_PACKAGE_MAX_LEN} bytes, like \"com.example.my_app\")"
        ));
    }
    if let Some(kw) = raw.split('.').find(|s| JAVA_KEYWORDS.contains(s)) {
        return Err(format!(
            "Prism.toml {key}: {raw:?} uses Java reserved keyword {kw:?} as a segment"
        ));
    }
    Ok(raw)
}

/// An associated domain (#191): `service:host`, with an optional
/// `?mode=developer|managed|developer+managed`. The services Apple knows:
/// `webcredentials` (passkeys, passwords), `applinks` (universal links),
/// `activitycontinuation`, `appclips`. The host may start with `*.`.
fn associated_domain(raw: &str) -> Result<String, String> {
    const SERVICES: [&str; 4] = [
        "webcredentials",
        "applinks",
        "activitycontinuation",
        "appclips",
    ];
    let entry = raw.trim();
    let err = || {
        format!(
            "Prism.toml [ios] associated_domains: {raw:?} is not service:host (\"webcredentials:example.com\"; services: {})",
            SERVICES.join(", ")
        )
    };
    let (service, rest) = entry.split_once(':').ok_or_else(err)?;
    let (host, mode) = match rest.split_once("?mode=") {
        Some((h, m)) => (h, Some(m)),
        None => (rest, None),
    };
    let host = host.to_ascii_lowercase();
    let bare = host.strip_prefix("*.").unwrap_or(&host);
    let host_ok = !bare.is_empty()
        && bare.contains('.')
        && !bare.starts_with(['.', '-'])
        && bare
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '.' || c == '-');
    let mode_ok = mode.is_none_or(|m| matches!(m, "developer" | "managed" | "developer+managed"));
    if !SERVICES.contains(&service) || !host_ok || !mode_ok {
        return Err(err());
    }
    Ok(match mode {
        Some(m) => format!("{service}:{host}?mode={m}"),
        None => format!("{service}:{host}"),
    })
}

/// A one-line TOML array of strings: `["a", 'b']` → `a`, `b`.
#[cfg(test)]
pub(crate) fn parse_list(raw: &str) -> Vec<String> {
    let inner = raw.trim().trim_start_matches('[').trim_end_matches(']');
    inner
        .split(',')
        .map(|s| s.trim().trim_matches(|c| c == '"' || c == '\'').to_string())
        .filter(|s| !s.is_empty())
        .collect()
}

impl Project {
    /// Sets the deployment targets on a command that runs `cargo` (directly
    /// or through a bundling script), except those the environment sets.
    pub fn deployment_env(&self, cmd: &mut Command) {
        for (var, version) in &self.deployment_targets {
            if std::env::var_os(var).is_none() {
                cmd.env(var, version);
            }
        }
    }
}

impl Project {
    /// The effective bundle ID for `target`: the platform section's
    /// `bundle_id` (or `[android] package`) when set, else `[app] bundle_id`.
    pub fn bundle_id_for(&self, target: crate::Target) -> &str {
        let override_id = match target {
            crate::Target::Ios => self.bundle_ids.ios.as_deref(),
            crate::Target::Macos => self.bundle_ids.macos.as_deref(),
            crate::Target::Android => self.bundle_ids.android.as_deref(),
            crate::Target::Linux => self.bundle_ids.linux.as_deref(),
            crate::Target::Windows => self.bundle_ids.windows.as_deref(),
            crate::Target::Tvos => self.bundle_ids.tvos.as_deref(),
            crate::Target::Watchos => self.bundle_ids.watchos.as_deref(),
            crate::Target::Visionos => self.bundle_ids.visionos.as_deref(),
            crate::Target::Web => None,
        };
        override_id.unwrap_or(&self.bundle_id)
    }

    /// The Android applicationId / package name: `[android] bundle_id` or
    /// `[android] package`, else `[app] bundle_id`.
    pub fn android_package(&self) -> &str {
        self.bundle_id_for(crate::Target::Android)
    }

    /// The Android versionCode: `[android] version_code`, else `[app] build`, else 1.
    pub fn version_code(&self) -> Result<u32, String> {
        let raw = self
            .version_code
            .as_deref()
            .or(self.build.as_deref())
            .unwrap_or("1");
        parse_version_code(raw)
    }
}

/// Play accepts versionCodes from 1 to 2,100,000,000.
pub fn parse_version_code(raw: &str) -> Result<u32, String> {
    match raw.trim().parse::<u32>() {
        Ok(v) if (1..=2_100_000_000).contains(&v) => Ok(v),
        _ => Err(format!(
            "versionCode must be a whole number from 1 to 2100000000 (Prism.toml [app] build or [android] version_code), not {raw:?}"
        )),
    }
}

fn languages(dir: &Path) -> Vec<String> {
    let mut langs: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            (p.extension()? == "json").then(|| p.file_stem()?.to_str().map(str::to_string))?
        })
        .collect();
    langs.sort();
    langs
}

/// Cargo's target directory, the workspace root, and the key of `package`'s
/// `prismsdk` dependency (its rename, else `prismsdk`).
fn cargo_dirs(root: &Path, package: &str) -> Result<(PathBuf, PathBuf, Option<String>), String> {
    let cargo = std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into());
    let out = Command::new(cargo)
        .args(["metadata", "--format-version", "1", "--no-deps"])
        .current_dir(root)
        .output()
        .map_err(|e| format!("cargo: {e}"))?;
    if !out.status.success() {
        return Err(String::from_utf8_lossy(&out.stderr).into_owned());
    }
    let v: serde_json::Value =
        serde_json::from_slice(&out.stdout).map_err(|e| format!("cargo metadata: {e}"))?;
    let dir = |k: &str| {
        v[k].as_str()
            .map(PathBuf::from)
            .ok_or_else(|| format!("cargo metadata: no {k}"))
    };
    Ok((
        dir("target_directory")?,
        dir("workspace_root")?,
        prism_dependency(&v, package),
    ))
}

/// The key `package` depends on `prismsdk` under, in `cargo metadata`.
pub(crate) fn prism_dependency(metadata: &serde_json::Value, package: &str) -> Option<String> {
    let pkg = metadata["packages"]
        .as_array()?
        .iter()
        .find(|p| p["name"] == package)?;
    // A normal dependency (not dev or build), on every target or some.
    let dep = pkg["dependencies"]
        .as_array()?
        .iter()
        .find(|d| d["name"] == "prismsdk" && d["kind"].is_null())?;
    Some(dep["rename"].as_str().unwrap_or("prismsdk").to_string())
}

impl Project {
    /// The prismsdk features `[permissions]` need (`prism/location`…), as
    /// `cargo build --features` takes them: the code of each protected
    /// resource the app declares is compiled in on Apple platforms.
    pub fn permission_features(&self) -> Vec<String> {
        let Some(dep) = &self.prism_dependency else {
            return Vec::new();
        };
        let mut features: Vec<String> = Vec::new();
        for (name, _) in &self.permissions {
            if let Some(f) = crate::privacy::permission_feature(name) {
                let f = format!("{dep}/{f}");
                if !features.contains(&f) {
                    features.push(f);
                }
            }
        }
        features
    }
}

#[cfg(test)]
#[path = "config_tests.rs"]
mod more_tests;

#[cfg(test)]
mod tests {
    #[test]
    fn parses_sections_and_comments() {
        let c = super::parse(
            "# app\n[app]\nname = \"My App\" # shown on the home screen\nicon = \"icon.png\"\n\n[ios]\nteam = \"ABC\"\n",
        );
        assert_eq!(c["app.name"], "My App");
        assert_eq!(c["app.icon"], "icon.png");
        assert_eq!(c["ios.team"], "ABC");
    }

    #[test]
    fn parses_store_settings() {
        let c = super::parse(
            "[app]\nbuild = 42\ncategory = \"public.app-category.games\"\n[android]\ntrack = \"beta\" # testers\n",
        );
        assert_eq!(c["app.build"], "42");
        assert_eq!(c["app.category"], "public.app-category.games");
        assert_eq!(c["android.track"], "beta");
    }

    #[test]
    fn deployment_targets_default_to_prisms_and_read_each_section() {
        let c = super::parse(
            "[ios]\ndeployment_target = \"18.0\"\n[macos]\ndeployment_target = \"14\"\n",
        );
        let get = |k: &str| c.get(k).cloned();
        let t = super::deployment_targets(get).unwrap();
        let find = |var: &str| t.iter().find(|(v, _)| *v == var).unwrap().1.clone();
        assert_eq!(find("IPHONEOS_DEPLOYMENT_TARGET"), "18.0");
        assert_eq!(find("MACOSX_DEPLOYMENT_TARGET"), "14");
        assert_eq!(find("TVOS_DEPLOYMENT_TARGET"), "17.0");
        assert_eq!(find("WATCHOS_DEPLOYMENT_TARGET"), "10.0");
        assert_eq!(find("XROS_DEPLOYMENT_TARGET"), "26.0");
        assert_eq!(t.len(), 5);
        let bad = super::parse("[watchos]\ndeployment_target = \"ten\"\n");
        let err = super::deployment_targets(|k| bad.get(k).cloned()).unwrap_err();
        assert!(err.contains("[watchos]"), "{err}");
    }

    #[test]
    fn checks_version_codes() {
        assert_eq!(super::parse_version_code("7"), Ok(7));
        assert_eq!(super::parse_version_code("2100000000"), Ok(2_100_000_000));
        assert!(super::parse_version_code("0").is_err());
        assert!(super::parse_version_code("2100000001").is_err());
        assert!(super::parse_version_code("1.2").is_err());
    }
}
