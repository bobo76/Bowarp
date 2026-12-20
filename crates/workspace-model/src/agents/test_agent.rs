use super::{
    ActivityPolicy, AgentDefinition, AgentIdentity, ArgumentSetting, BellPrecedence,
    HookArtifactKind, HookArtifactPlan, HookNamePolicy, HookProtocol, LaunchPlan, NoStatusPolicy,
    Presentation, StatusPolicy, SubagentHooks, WorkingSpinner,
};

pub(super) const DEFINITION: AgentDefinition = AgentDefinition {
    identity: AgentIdentity {
        cli_selector: "test-agent",
        saved_kind: "test-agent-kind",
        label: "Test Agent",
    },
    presentation: Presentation {
        icon_asset: "icons/agentws/agent-spark.svg",
        tint_rgb: None,
        working_spinner: WorkingSpinner::Never,
    },
    launch: LaunchPlan {
        executable: "test-agent",
        argument_setting: ArgumentSetting {
            key: "test_agent_args",
            caption: "Test Agent arguments",
            placeholder: "--example",
        },
        environment: &[],
        inherited_markers: &[],
        shell_after_normal_exit: false,
        resume_flag: None,
        prompt_flag: None,
    },
    hooks: HookProtocol {
        artifact: HookArtifactPlan {
            kind: HookArtifactKind::SettingsFile,
            launch_flag: "--settings",
            shell_env: "AGENTWS_TEST_AGENT_SETTINGS",
            resource_suffix: "-test-agent-settings.json",
            events: &["PreToolUse"],
            timeout_secs: 5,
            generate: super::claude::settings,
        },
        name_policy: HookNamePolicy::DirectOnly,
        decode: super::claude::decode_hook_event,
        subagents: SubagentHooks {
            spawn_tools: &[],
            unnamed_start: false,
        },
    },
    mode: None,
    status: StatusPolicy {
        activity: ActivityPolicy::FullHooks,
        without_status: NoStatusPolicy::Quiet,
        bell: BellPrecedence::Bell,
    },
    image_paste: None,
};
