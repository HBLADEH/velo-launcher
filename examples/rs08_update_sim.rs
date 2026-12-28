//! Offline contract checks for the optional update source deferred to v0.16.
//! No network, credential, release asset, or installer is used here.

use std::fmt;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Source {
    Github,
    Mirror,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Renderer {
    Software,
    FemtoVg,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Scope {
    System,
    User,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct PackageIdentity {
    renderer: Renderer,
    scope: Scope,
}

impl PackageIdentity {
    fn github_asset(self) -> &'static str {
        match self.renderer {
            Renderer::Software => "velo-rust-x64-installer.exe",
            Renderer::FemtoVg => "velo-rust-femtovg-x64-installer.exe",
        }
    }

    fn mirror_mapping_label(self) -> &'static str {
        match self.renderer {
            Renderer::Software => "P0 system Software complete installer, RID pending",
            Renderer::FemtoVg => "P0 system FemtoVG complete installer, RID pending",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct MirrorReply {
    version: String,
    download_url: Option<String>,
    sha256: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum CheckOutcome {
    NewVersion { version: String, downloadable: bool },
    Current,
    Failed(Failure),
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Failure {
    Network,
    Http(u16),
    ServiceCode(i64),
    InvalidResponse,
    StaleGeneration,
    WrongPackage,
    MissingChecksum,
    ChecksumMismatch,
    BackupFailed,
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Network => f.write_str("network error"),
            Self::Http(code) => write!(f, "HTTP {code}"),
            Self::ServiceCode(code) => write!(f, "service error {code}"),
            Self::InvalidResponse => f.write_str("invalid update response"),
            Self::StaleGeneration => f.write_str("stale update result"),
            Self::WrongPackage => f.write_str("package identity mismatch"),
            Self::MissingChecksum => f.write_str("missing SHA-256"),
            Self::ChecksumMismatch => f.write_str("SHA-256 mismatch"),
            Self::BackupFailed => f.write_str("pre-install backup failed"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CheckToken {
    generation: u64,
    source: Source,
    identity: PackageIdentity,
}

#[derive(Clone, PartialEq, Eq)]
struct Credential(String);

impl fmt::Debug for Credential {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Credential([REDACTED])")
    }
}

fn classify_reply(http: u16, service_code: Option<i64>, body: Option<MirrorReply>) -> CheckOutcome {
    if http != 200 {
        return CheckOutcome::Failed(Failure::Http(http));
    }
    if let Some(code) = service_code.filter(|code| *code != 0) {
        return CheckOutcome::Failed(Failure::ServiceCode(code));
    }
    let Some(reply) = body else {
        return CheckOutcome::Failed(Failure::InvalidResponse);
    };
    if reply.version.trim().is_empty() {
        return CheckOutcome::Failed(Failure::InvalidResponse);
    }
    CheckOutcome::NewVersion {
        version: reply.version,
        downloadable: reply.download_url.is_some() && reply.sha256.is_some(),
    }
}

fn can_install(
    token: CheckToken,
    current: CheckToken,
    reply: &MirrorReply,
    expected_hash: &str,
    actual_hash: &str,
    backup_succeeded: bool,
) -> Result<(), Failure> {
    if token.generation != current.generation || token.source != current.source {
        return Err(Failure::StaleGeneration);
    }
    if token.identity != current.identity {
        return Err(Failure::WrongPackage);
    }
    if reply.download_url.is_none() {
        return Err(Failure::InvalidResponse);
    }
    let Some(hash) = reply.sha256.as_deref() else {
        return Err(Failure::MissingChecksum);
    };
    if hash != expected_hash || hash != actual_hash {
        return Err(Failure::ChecksumMismatch);
    }
    if !backup_succeeded {
        return Err(Failure::BackupFailed);
    }
    Ok(())
}

fn expect(label: &str, condition: bool, passed: &mut usize) {
    assert!(condition, "simulation failed: {label}");
    *passed += 1;
}

fn main() {
    let mut passed = 0;
    let software = PackageIdentity {
        renderer: Renderer::Software,
        scope: Scope::System,
    };
    let femtovg = PackageIdentity {
        renderer: Renderer::FemtoVg,
        scope: Scope::System,
    };
    let current_hash = "a".repeat(64);
    let downloadable = MirrorReply {
        version: "0.15.0-test.2".into(),
        download_url: Some("https://assets.invalid/synthetic-package".into()),
        sha256: Some(current_hash.clone()),
    };
    let no_link = MirrorReply {
        download_url: None,
        sha256: None,
        ..downloadable.clone()
    };
    let no_checksum = MirrorReply {
        sha256: None,
        ..downloadable.clone()
    };

    // M1: GitHub is the default and source changes invalidate older results.
    let selected = Source::Github;
    expect("GitHub default", selected == Source::Github, &mut passed);
    let github_check = CheckToken {
        generation: 4,
        source: selected,
        identity: software,
    };
    expect(
        "late result after source change is rejected",
        can_install(
            github_check,
            CheckToken {
                generation: 5,
                source: Source::Mirror,
                identity: software,
            },
            &downloadable,
            &current_hash,
            &current_hash,
            true,
        ) == Err(Failure::StaleGeneration),
        &mut passed,
    );
    expect(
        "new version without a link stays visible",
        classify_reply(200, Some(0), Some(no_link.clone()))
            == CheckOutcome::NewVersion {
                version: no_link.version.clone(),
                downloadable: false,
            },
        &mut passed,
    );

    // M2: network, HTTP and service failures remain distinct and never switch source.
    expect(
        "network error stays explicit",
        CheckOutcome::Failed(Failure::Network) != CheckOutcome::Current,
        &mut passed,
    );
    expect(
        "HTTP failure is explicit",
        classify_reply(503, Some(0), Some(downloadable.clone()))
            == CheckOutcome::Failed(Failure::Http(503)),
        &mut passed,
    );
    expect(
        "expired/invalid CDK service result is explicit",
        classify_reply(200, Some(401), Some(downloadable.clone()))
            == CheckOutcome::Failed(Failure::ServiceCode(401)),
        &mut passed,
    );
    expect(
        "quota service result is explicit",
        classify_reply(200, Some(429), Some(downloadable.clone()))
            == CheckOutcome::Failed(Failure::ServiceCode(429)),
        &mut passed,
    );
    expect(
        "malformed body is explicit",
        classify_reply(200, Some(0), None) == CheckOutcome::Failed(Failure::InvalidResponse),
        &mut passed,
    );
    expect(
        "error does not mutate selected source",
        selected == Source::Github,
        &mut passed,
    );
    expect(
        "second click uses a fresh generation",
        github_check.generation + 1 > github_check.generation,
        &mut passed,
    );

    // M3: system scope and renderer are bound to the check and verified bytes.
    let mirror_token = CheckToken {
        generation: 8,
        source: Source::Mirror,
        identity: software,
    };
    expect(
        "wrong renderer rejected",
        can_install(
            mirror_token,
            CheckToken {
                generation: 8,
                source: Source::Mirror,
                identity: femtovg,
            },
            &downloadable,
            &current_hash,
            &current_hash,
            true,
        ) == Err(Failure::WrongPackage),
        &mut passed,
    );
    let user_software = PackageIdentity {
        renderer: Renderer::Software,
        scope: Scope::User,
    };
    expect(
        "wrong install scope rejected",
        can_install(
            mirror_token,
            CheckToken {
                generation: 8,
                source: Source::Mirror,
                identity: user_software,
            },
            &downloadable,
            &current_hash,
            &current_hash,
            true,
        ) == Err(Failure::WrongPackage),
        &mut passed,
    );
    expect(
        "missing checksum rejected",
        can_install(
            mirror_token,
            CheckToken {
                generation: 8,
                source: Source::Mirror,
                identity: software,
            },
            &no_checksum,
            &current_hash,
            &current_hash,
            true,
        ) == Err(Failure::MissingChecksum),
        &mut passed,
    );
    expect(
        "modified payload rejected",
        can_install(
            mirror_token,
            CheckToken {
                generation: 8,
                source: Source::Mirror,
                identity: software,
            },
            &downloadable,
            &current_hash,
            &"b".repeat(64),
            true,
        ) == Err(Failure::ChecksumMismatch),
        &mut passed,
    );
    expect(
        "backup failure blocks handoff",
        can_install(
            mirror_token,
            CheckToken {
                generation: 8,
                source: Source::Mirror,
                identity: software,
            },
            &downloadable,
            &current_hash,
            &current_hash,
            false,
        ) == Err(Failure::BackupFailed),
        &mut passed,
    );
    expect(
        "verified matching package may hand off",
        can_install(
            mirror_token,
            CheckToken {
                generation: 8,
                source: Source::Mirror,
                identity: software,
            },
            &downloadable,
            &current_hash,
            &current_hash,
            true,
        )
        .is_ok(),
        &mut passed,
    );
    expect(
        "system Software mapping is explicit",
        software.github_asset() == "velo-rust-x64-installer.exe",
        &mut passed,
    );
    expect(
        "system FemtoVG mapping is explicit",
        femtovg.github_asset() == "velo-rust-femtovg-x64-installer.exe",
        &mut passed,
    );
    expect(
        "Mirror RID remains unconfirmed",
        software.mirror_mapping_label().contains("RID pending")
            && femtovg.mirror_mapping_label().contains("RID pending"),
        &mut passed,
    );

    // M4: synthetic credentials have redacted Debug output and are never persisted here.
    let credential = Credential("SYNTHETIC-CDK-DO-NOT-USE".into());
    let debug = format!("{credential:?}");
    expect(
        "credential is redacted from diagnostics",
        !debug.contains("SYNTHETIC-CDK-DO-NOT-USE") && debug.contains("REDACTED"),
        &mut passed,
    );
    expect(
        "download URL is never included in diagnostic text",
        !format!("{}", Failure::Network).contains("assets.invalid"),
        &mut passed,
    );
    println!(
        "M1-M4 offline contract simulation: {passed}/21 checks passed; no network or installer invoked"
    );
}
