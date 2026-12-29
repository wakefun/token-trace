use serde::{Deserialize, Serialize};

/// Canonical category of a local AI Harness matching `README.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum HarnessCategory {
    Cli,
    IdeDesktop,
    IdeExtension,
}

impl HarnessCategory {
    pub const ALL: [HarnessCategory; 3] = [
        HarnessCategory::Cli,
        HarnessCategory::IdeDesktop,
        HarnessCategory::IdeExtension,
    ];

    pub fn display_name_zh(self) -> &'static str {
        match self {
            HarnessCategory::Cli => "CLI 与终端 AI Harness",
            HarnessCategory::IdeDesktop => "AI IDE 与桌面客户端",
            HarnessCategory::IdeExtension => "IDE 扩展与插件 Harness",
        }
    }
}

/// Implementation status for a registered harness in the current Token Trace release.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum ImplementationStatus {
    Active,
    Planned,
}

/// Capability flags describing which telemetry dimensions a harness provider supports.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ProviderCapabilities {
    pub token_usage: bool,
    pub cache_metrics: bool,
    pub thinking_tokens: bool,
    pub ttft_and_streaming: bool,
    pub subagent_attribution: bool,
    pub compaction_tracking: bool,
    pub routing_variants: bool,
    pub context_window: bool,
    pub workspace_provenance: bool,
    pub live_watch: bool,
}

impl ProviderCapabilities {
    pub const FULL_ANTIGRAVITY: Self = Self {
        token_usage: true,
        cache_metrics: true,
        thinking_tokens: true,
        ttft_and_streaming: true,
        subagent_attribution: true,
        compaction_tracking: true,
        routing_variants: true,
        context_window: true,
        workspace_provenance: true,
        live_watch: true,
    };

    pub const PLANNED_DEFAULT: Self = Self {
        token_usage: true,
        cache_metrics: false,
        thinking_tokens: false,
        ttft_and_streaming: false,
        subagent_attribution: false,
        compaction_tracking: false,
        routing_variants: false,
        context_window: false,
        workspace_provenance: true,
        live_watch: true,
    };
}

/// Canonical identifier for all 25 local AI Harnesses enumerated in `README.md`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub enum HarnessId {
    // 14 CLI & Terminal AI Harnesses
    ClaudeCode,
    CodexCli,
    GeminiCli,
    OpenCode,
    Aider,
    Goose,
    Amp,
    Pi,
    Crush,
    GitHubCopilotCli,
    QwenCode,
    KimiCli,
    FactoryDroid,
    OpenClaw,

    // 6 AI IDE & Desktop Clients
    Cursor,
    Windsurf,
    GoogleAntigravity,
    CodexApp,
    ZedAi,
    Trae,

    // 5 IDE Extensions & Plugin Harnesses
    Cline,
    RooCode,
    KiloCode,
    Continue,
    GitHubCopilotExtension,
}

impl HarnessId {
    pub fn descriptor(self) -> &'static HarnessDescriptor {
        HARNESS_CATALOG
            .iter()
            .find(|d| d.id == self)
            .expect("all HarnessId variants must exist in HARNESS_CATALOG")
    }

    pub fn display_name(self) -> &'static str {
        self.descriptor().display_name
    }

    pub fn slug(self) -> &'static str {
        self.descriptor().slug
    }

    pub fn category(self) -> HarnessCategory {
        self.descriptor().category
    }

    pub fn status(self) -> ImplementationStatus {
        self.descriptor().status
    }
}

/// Metadata descriptor for one registered AI Harness.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HarnessDescriptor {
    pub id: HarnessId,
    pub slug: &'static str,
    pub display_name: &'static str,
    pub category: HarnessCategory,
    pub status: ImplementationStatus,
    pub capabilities: ProviderCapabilities,
    pub default_locations_hint: &'static str,
}

/// Authoritative catalog of all 25 AI Harnesses listed in `README.md` (14 CLI, 6 IDE/Desktop, 5 IDE Extension).
pub const HARNESS_CATALOG: &[HarnessDescriptor] = &[
    // --- CLI 与终端 AI Harness (14) ---
    HarnessDescriptor {
        id: HarnessId::ClaudeCode,
        slug: "claude-code",
        display_name: "Claude Code",
        category: HarnessCategory::Cli,
        status: ImplementationStatus::Planned,
        capabilities: ProviderCapabilities::PLANNED_DEFAULT,
        default_locations_hint: "~/.claude/projects/",
    },
    HarnessDescriptor {
        id: HarnessId::CodexCli,
        slug: "codex-cli",
        display_name: "Codex CLI",
        category: HarnessCategory::Cli,
        status: ImplementationStatus::Planned,
        capabilities: ProviderCapabilities::PLANNED_DEFAULT,
        default_locations_hint: "~/.codex/sessions/",
    },
    HarnessDescriptor {
        id: HarnessId::GeminiCli,
        slug: "gemini-cli",
        display_name: "Gemini CLI",
        category: HarnessCategory::Cli,
        status: ImplementationStatus::Planned,
        capabilities: ProviderCapabilities::PLANNED_DEFAULT,
        default_locations_hint: "~/.gemini/tmp/",
    },
    HarnessDescriptor {
        id: HarnessId::OpenCode,
        slug: "opencode",
        display_name: "OpenCode",
        category: HarnessCategory::Cli,
        status: ImplementationStatus::Planned,
        capabilities: ProviderCapabilities::PLANNED_DEFAULT,
        default_locations_hint: "~/.local/share/opencode/",
    },
    HarnessDescriptor {
        id: HarnessId::Aider,
        slug: "aider",
        display_name: "Aider",
        category: HarnessCategory::Cli,
        status: ImplementationStatus::Planned,
        capabilities: ProviderCapabilities::PLANNED_DEFAULT,
        default_locations_hint: ".aider.chat.history.md",
    },
    HarnessDescriptor {
        id: HarnessId::Goose,
        slug: "goose",
        display_name: "Goose",
        category: HarnessCategory::Cli,
        status: ImplementationStatus::Planned,
        capabilities: ProviderCapabilities::PLANNED_DEFAULT,
        default_locations_hint: "~/.local/share/goose/sessions/",
    },
    HarnessDescriptor {
        id: HarnessId::Amp,
        slug: "amp",
        display_name: "Amp",
        category: HarnessCategory::Cli,
        status: ImplementationStatus::Planned,
        capabilities: ProviderCapabilities::PLANNED_DEFAULT,
        default_locations_hint: "~/.local/share/amp/",
    },
    HarnessDescriptor {
        id: HarnessId::Pi,
        slug: "pi",
        display_name: "Pi",
        category: HarnessCategory::Cli,
        status: ImplementationStatus::Planned,
        capabilities: ProviderCapabilities::PLANNED_DEFAULT,
        default_locations_hint: "~/.pi/agent/sessions/",
    },
    HarnessDescriptor {
        id: HarnessId::Crush,
        slug: "crush",
        display_name: "Crush",
        category: HarnessCategory::Cli,
        status: ImplementationStatus::Planned,
        capabilities: ProviderCapabilities::PLANNED_DEFAULT,
        default_locations_hint: ".crush/",
    },
    HarnessDescriptor {
        id: HarnessId::GitHubCopilotCli,
        slug: "github-copilot-cli",
        display_name: "GitHub Copilot CLI",
        category: HarnessCategory::Cli,
        status: ImplementationStatus::Planned,
        capabilities: ProviderCapabilities::PLANNED_DEFAULT,
        default_locations_hint: "~/.copilot/",
    },
    HarnessDescriptor {
        id: HarnessId::QwenCode,
        slug: "qwen-code",
        display_name: "Qwen Code",
        category: HarnessCategory::Cli,
        status: ImplementationStatus::Planned,
        capabilities: ProviderCapabilities::PLANNED_DEFAULT,
        default_locations_hint: "~/.qwen/",
    },
    HarnessDescriptor {
        id: HarnessId::KimiCli,
        slug: "kimi-cli",
        display_name: "Kimi CLI",
        category: HarnessCategory::Cli,
        status: ImplementationStatus::Planned,
        capabilities: ProviderCapabilities::PLANNED_DEFAULT,
        default_locations_hint: "~/.kimi/",
    },
    HarnessDescriptor {
        id: HarnessId::FactoryDroid,
        slug: "factory-droid",
        display_name: "Factory Droid",
        category: HarnessCategory::Cli,
        status: ImplementationStatus::Planned,
        capabilities: ProviderCapabilities::PLANNED_DEFAULT,
        default_locations_hint: "~/.factory/",
    },
    HarnessDescriptor {
        id: HarnessId::OpenClaw,
        slug: "openclaw",
        display_name: "OpenClaw",
        category: HarnessCategory::Cli,
        status: ImplementationStatus::Planned,
        capabilities: ProviderCapabilities::PLANNED_DEFAULT,
        default_locations_hint: "~/.openclaw/",
    },
    // --- AI IDE 与桌面客户端 (6) ---
    HarnessDescriptor {
        id: HarnessId::Cursor,
        slug: "cursor",
        display_name: "Cursor",
        category: HarnessCategory::IdeDesktop,
        status: ImplementationStatus::Planned,
        capabilities: ProviderCapabilities::PLANNED_DEFAULT,
        default_locations_hint: "%APPDATA%/Cursor/User/globalStorage/",
    },
    HarnessDescriptor {
        id: HarnessId::Windsurf,
        slug: "windsurf",
        display_name: "Windsurf",
        category: HarnessCategory::IdeDesktop,
        status: ImplementationStatus::Planned,
        capabilities: ProviderCapabilities::PLANNED_DEFAULT,
        default_locations_hint: "~/.codeium/windsurf/",
    },
    HarnessDescriptor {
        id: HarnessId::GoogleAntigravity,
        slug: "google-antigravity",
        display_name: "Google Antigravity",
        category: HarnessCategory::IdeDesktop,
        status: ImplementationStatus::Active,
        capabilities: ProviderCapabilities::FULL_ANTIGRAVITY,
        default_locations_hint: "~/.gemini/antigravity, ~/.gemini/antigravity-cli",
    },
    HarnessDescriptor {
        id: HarnessId::CodexApp,
        slug: "codex-app",
        display_name: "Codex App",
        category: HarnessCategory::IdeDesktop,
        status: ImplementationStatus::Planned,
        capabilities: ProviderCapabilities::PLANNED_DEFAULT,
        default_locations_hint: "~/.codex/",
    },
    HarnessDescriptor {
        id: HarnessId::ZedAi,
        slug: "zed-ai",
        display_name: "Zed AI",
        category: HarnessCategory::IdeDesktop,
        status: ImplementationStatus::Planned,
        capabilities: ProviderCapabilities::PLANNED_DEFAULT,
        default_locations_hint: "%LOCALAPPDATA%/Zed/db/",
    },
    HarnessDescriptor {
        id: HarnessId::Trae,
        slug: "trae",
        display_name: "Trae",
        category: HarnessCategory::IdeDesktop,
        status: ImplementationStatus::Planned,
        capabilities: ProviderCapabilities::PLANNED_DEFAULT,
        default_locations_hint: "%APPDATA%/Trae/User/globalStorage/",
    },
    // --- IDE 扩展与插件 Harness (5) ---
    HarnessDescriptor {
        id: HarnessId::Cline,
        slug: "cline",
        display_name: "Cline",
        category: HarnessCategory::IdeExtension,
        status: ImplementationStatus::Planned,
        capabilities: ProviderCapabilities::PLANNED_DEFAULT,
        default_locations_hint: "VS Code globalStorage/saoudrizwan.claude-dev/",
    },
    HarnessDescriptor {
        id: HarnessId::RooCode,
        slug: "roo-code",
        display_name: "Roo Code",
        category: HarnessCategory::IdeExtension,
        status: ImplementationStatus::Planned,
        capabilities: ProviderCapabilities::PLANNED_DEFAULT,
        default_locations_hint: "VS Code globalStorage/rooveterinaryinc.roo-cline/",
    },
    HarnessDescriptor {
        id: HarnessId::KiloCode,
        slug: "kilo-code",
        display_name: "Kilo Code",
        category: HarnessCategory::IdeExtension,
        status: ImplementationStatus::Planned,
        capabilities: ProviderCapabilities::PLANNED_DEFAULT,
        default_locations_hint: "VS Code globalStorage/kilocode.kilo-code/",
    },
    HarnessDescriptor {
        id: HarnessId::Continue,
        slug: "continue",
        display_name: "Continue",
        category: HarnessCategory::IdeExtension,
        status: ImplementationStatus::Planned,
        capabilities: ProviderCapabilities::PLANNED_DEFAULT,
        default_locations_hint: "~/.continue/sessions/",
    },
    HarnessDescriptor {
        id: HarnessId::GitHubCopilotExtension,
        slug: "github-copilot-extension",
        display_name: "GitHub Copilot (VS Code / JetBrains)",
        category: HarnessCategory::IdeExtension,
        status: ImplementationStatus::Planned,
        capabilities: ProviderCapabilities::PLANNED_DEFAULT,
        default_locations_hint: "VS Code / JetBrains Copilot logs",
    },
];

pub fn harness_catalog() -> &'static [HarnessDescriptor] {
    HARNESS_CATALOG
}

pub fn active_harnesses() -> impl Iterator<Item = &'static HarnessDescriptor> {
    HARNESS_CATALOG
        .iter()
        .filter(|d| d.status == ImplementationStatus::Active)
}

pub fn harnesses_by_category(
    category: HarnessCategory,
) -> impl Iterator<Item = &'static HarnessDescriptor> {
    HARNESS_CATALOG
        .iter()
        .filter(move |d| d.category == category)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn catalog_matches_readme_25_harnesses() {
        let catalog = harness_catalog();
        assert_eq!(catalog.len(), 25);

        let cli_count = harnesses_by_category(HarnessCategory::Cli).count();
        let ide_count = harnesses_by_category(HarnessCategory::IdeDesktop).count();
        let ext_count = harnesses_by_category(HarnessCategory::IdeExtension).count();
        assert_eq!(cli_count, 14);
        assert_eq!(ide_count, 6);
        assert_eq!(ext_count, 5);

        let ids: HashSet<HarnessId> = catalog.iter().map(|d| d.id).collect();
        let slugs: HashSet<&str> = catalog.iter().map(|d| d.slug).collect();
        let names: HashSet<&str> = catalog.iter().map(|d| d.display_name).collect();
        assert_eq!(ids.len(), 25);
        assert_eq!(slugs.len(), 25);
        assert_eq!(names.len(), 25);

        let active: Vec<_> = active_harnesses().collect();
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].id, HarnessId::GoogleAntigravity);
        assert_eq!(active[0].display_name, "Google Antigravity");
        assert!(active[0].capabilities.cache_metrics);
        assert!(active[0].capabilities.subagent_attribution);

        let planned_count = catalog
            .iter()
            .filter(|d| d.status == ImplementationStatus::Planned)
            .count();
        assert_eq!(planned_count, 24);
    }
}
