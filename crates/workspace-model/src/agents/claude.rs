use std::io;
use std::path::Path;

use serde_json::json;

use super::{
    ActivityPolicy, AgentDefinition, AgentId, AgentIdentity, ArgumentSetting, ArtifactFile,
    BellPrecedence, HookArtifactKind, HookArtifactPlan, HookNamePolicy, HookProtocol,
    ImagePasteKeys, LaunchPlan, NoStatusPolicy, Presentation, StatusPolicy, SubagentHooks,
    WorkingSpinner, claude_settings_json, hook_program_str,
};

const HOOK_EVENTS: &[&str] = &[
    "UserPromptSubmit",
    "PreToolUse",
    "PostToolUse",
    "PostToolUseFailure",
    "PermissionRequest",
    "PermissionDenied",
    "Notification",
    "Stop",
    "StopFailure",
    "SubagentStart",
    "SubagentStop",
];
const HOOK_TIMEOUT_SECS: u64 = 5;

pub const DEFINITION: AgentDefinition = AgentDefinition {
    identity: AgentIdentity {
        cli_selector: "claude",
        saved_kind: "claude-code",
        label: "Claude Code",
    },
    presentation: Presentation {
        icon_asset: "icons/agentws/agent-spark.svg",
        tint_rgb: Some(0xd97757),
        working_spinner: WorkingSpinner::WhenTitleHidden,
    },
    launch: LaunchPlan {
        executable: "claude",
        argument_setting: ArgumentSetting {
            key: "claude_args",
            caption: "Claude Code arguments",
            placeholder: "--model opus",
        },
        environment: &[],
        inherited_markers: &[
            "AI_AGENT",
            "CLAUDECODE",
            "CLAUDE_CODE_CHILD_SESSION",
            "CLAUDE_CODE_ENTRYPOINT",
            "CLAUDE_CODE_EXECPATH",
            "CLAUDE_CODE_MESSAGING_SOCKET",
            "CLAUDE_CODE_MESSAGING_TOKEN",
            "CLAUDE_CODE_SESSION_ATTENDED",
            "CLAUDE_CODE_SESSION_ID",
            "CLAUDE_CODE_VERSION",
            "CLAUDE_EFFORT",
            "CLAUDE_PID",
        ],
        shell_after_normal_exit: true,
        resume_flag: Some("--resume"),
        // `claude [options] [prompt]`: after a variadic flag (--allowedTools) the prompt would
        // be one of its values, so the app puts it before the user's arguments.
        prompt_flag: None,
    },
    hooks: HookProtocol {
        artifact: HookArtifactPlan {
            kind: HookArtifactKind::SettingsFile,
            launch_flag: "--settings",
            shell_env: "AGENTWS_CLAUDE_SETTINGS",
            resource_suffix: "-claude-settings.json",
            events: HOOK_EVENTS,
            timeout_secs: HOOK_TIMEOUT_SECS,
            generate: settings,
        },
        name_policy: HookNamePolicy::DirectOnly,
        decode: decode_hook_event,
        subagents: SubagentHooks {
            spawn_tools: &["Agent", "Task"],
            unnamed_start: false,
        },
    },
    mode: None,
    status: StatusPolicy {
        activity: ActivityPolicy::FullHooks,
        without_status: NoStatusPolicy::Unavailable,
        bell: BellPrecedence::Hooks,
    },
    // Ctrl+V, but Alt+V on Windows and in WSL, where Ctrl+V is the terminal's text paste.
    image_paste: Some(ImagePasteKeys {
        unix: b"\x16",
        windows: b"\x1bv",
    }),
};
pub const CLAUDE: AgentId = AgentId(DEFINITION.identity.cli_selector);

pub(super) fn decode_hook_event(name: &str, detail: Option<&str>) -> Option<super::HookSemantic> {
    use super::HookSemantic as Semantic;

    match name {
        "UserPromptSubmit" => Some(Semantic::PromptSubmitted),
        "PreToolUse" => Some(Semantic::ToolStarted),
        "PostToolUse" | "PostToolUseFailure" | "PermissionDenied" => Some(Semantic::ToolFinished),
        "PermissionRequest" => Some(Semantic::PermissionRequested),
        "Stop" | "StopFailure" => Some(Semantic::Stopped),
        "Notification" => match detail? {
            "idle_prompt" => Some(Semantic::Stopped),
            "permission_prompt" => Some(Semantic::PermissionRequested),
            "elicitation_dialog" | "elicitation_url_dialog" | "agent_needs_input" => {
                Some(Semantic::ReplyRequested)
            }
            _ => None,
        },
        _ => None,
    }
}

pub(super) fn settings(
    hook_program: &Path,
    events: &[&str],
    timeout_secs: u64,
) -> io::Result<Vec<ArtifactFile>> {
    // `args`, even empty, makes Claude Code start the program itself, without a shell: `command`
    // is then a plain path, not to be quoted. `onFailure`: these hooks only report status, but
    // in Code Mode a `PreToolUse` hook that times out refuses the tool call unless told not to.
    let handler = json!([{
        "hooks": [{
            "type": "command",
            "command": hook_program_str(hook_program)?,
            "args": [],
            "timeout": timeout_secs,
            "onFailure": "continue"
        }]
    }]);
    let contents = serde_json::to_string_pretty(&claude_settings_json(events, handler))
        .expect("settings serialize");
    Ok(vec![ArtifactFile {
        name: "settings.json",
        contents,
    }])
}
