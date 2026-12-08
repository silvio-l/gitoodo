//! Which agent runs the orchestrator chat (#425): Claude Code in stream-json mode, Gemini CLI over
//! ACP or Codex over its app server, each with the same `gitoodo mcp` tools, instructions and
//! model choice.

use super::events::ChatEvent;
use super::session::{ChatConfig, ChatSession, MCP_SERVER, instructions, mcp_args};
use crate::agent::{AgentConfig, AgentKind, AgentSession, McpServer, Transport};
use std::path::PathBuf;
use std::sync::Arc;

/// How the chat is started.
#[derive(Debug, Clone)]
pub enum ChatLaunch {
    Claude(ChatConfig),
    /// Gemini CLI (ACP) or Codex (app server), through [`crate::agent::start`].
    Agent(AgentConfig),
}

/// The launch of the chat on `kind`. `program` is the agent's program as the shared resolver found
/// it ([`crate::agent::acp::detect_readiness`]), the same path the settings call ready; every
/// agent starts exactly that path, with its folder and the agent folders on `PATH` (#338), never
/// a bare name. Gemini CLI and Codex get `gitoodo mcp` as their only MCP server (narrowed to the
/// scope), the orchestrator instructions and the picked model; they cannot resume a Claude
/// session, so `resume` is dropped.
#[must_use]
pub fn plan(kind: AgentKind, mut config: ChatConfig, program: PathBuf) -> ChatLaunch {
    if kind.transport() == Transport::StreamJson {
        config.path =
            crate::agent::detect::launch_path(&program, &crate::agent::detect::search_dirs());
        config.program = Some(program.display().to_string());
        return ChatLaunch::Claude(config);
    }
    let mut agent = AgentConfig::new(kind, program);
    agent.cwd = config.cwd;
    agent.model = config.model;
    agent.mcp_servers = vec![McpServer {
        name: MCP_SERVER.to_owned(),
        command: config.cli,
        args: mcp_args(&config.scope),
    }];
    agent.instructions = Some(crate::knowledge::with_section(
        instructions(&config.scope, config.language.as_deref()),
        &config.knowledge,
    ));
    ChatLaunch::Agent(agent)
}

/// Starts the planned chat; every event goes to `emit`, the last one is [`ChatEvent::Ended`].
///
/// # Errors
/// The program cannot be started.
pub fn start(
    launch: &ChatLaunch,
    emit: Arc<dyn Fn(ChatEvent) + Send + Sync>,
) -> Result<AgentSession, String> {
    match launch {
        ChatLaunch::Claude(config) => Ok(Box::new(ChatSession::start(config, emit)?)),
        ChatLaunch::Agent(config) => crate::agent::start(config, emit),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::orchestrator_chat::ChatScope;

    fn config(scope: ChatScope) -> ChatConfig {
        ChatConfig {
            program: None,
            cli: PathBuf::from("/opt/gitoodo"),
            resume: Some("earlier".into()),
            cwd: Some(PathBuf::from("/tmp/chat")),
            scope,
            model: Some("gemini-2.5-pro".into()),
            path: None,
            language: Some("Spanish".into()),
            knowledge: String::new(),
        }
    }

    #[test]
    fn claude_keeps_its_stream_json_chat_and_resume() {
        let ChatLaunch::Claude(chat) = plan(
            AgentKind::ClaudeCode,
            config(ChatScope::All),
            PathBuf::from("/Users/a/.local/bin/claude"),
        ) else {
            panic!("Claude Code runs the stream-json chat");
        };
        assert_eq!(chat.resume.as_deref(), Some("earlier"));
    }

    /// The chat starts the path the settings call ready (#338), not a bare `claude` that an app
    /// started from the Finder cannot find on its short `PATH`.
    #[cfg(unix)]
    #[test]
    fn claude_starts_the_resolved_program_with_its_folder_on_path() {
        let ChatLaunch::Claude(chat) = plan(
            AgentKind::ClaudeCode,
            config(ChatScope::All),
            PathBuf::from("/Users/a/.local/bin/claude"),
        ) else {
            panic!("Claude Code runs the stream-json chat");
        };
        assert_eq!(chat.program.as_deref(), Some("/Users/a/.local/bin/claude"));
        let path = chat.path.clone().expect("a PATH for the child");
        assert!(
            path.starts_with("/Users/a/.local/bin"),
            "the program's folder first: {path}"
        );
        let command = crate::orchestrator_chat::build_command(&chat);
        assert_eq!(command.as_std().get_program(), "/Users/a/.local/bin/claude");
        assert!(
            command
                .as_std()
                .get_envs()
                .any(|(k, v)| k == "PATH" && v.is_some_and(|v| v == path.as_str()))
        );
    }

    #[test]
    fn gemini_and_codex_get_the_gitoodo_tools_instructions_and_model() {
        for kind in [AgentKind::Gemini, AgentKind::Codex] {
            let scope = ChatScope::Repo {
                account: "a".into(),
                repo: "o/r".into(),
            };
            let ChatLaunch::Agent(agent) =
                plan(kind, config(scope.clone()), PathBuf::from("/bin/agent"))
            else {
                panic!("{kind:?} runs as an agent session");
            };
            assert_eq!(agent.kind, kind);
            assert_eq!(agent.program, PathBuf::from("/bin/agent"));
            assert_eq!(agent.model.as_deref(), Some("gemini-2.5-pro"));
            assert_eq!(agent.cwd, Some(PathBuf::from("/tmp/chat")));
            assert_eq!(
                agent.mcp_servers,
                vec![McpServer {
                    name: "gitoodo".into(),
                    command: PathBuf::from("/opt/gitoodo"),
                    args: mcp_args(&scope),
                }]
            );
            assert_eq!(agent.mcp_servers[0].args[..2], ["mcp", "--scope"]);
            assert_eq!(
                agent.instructions,
                Some(instructions(&scope, Some("Spanish")))
            );
            assert!(
                agent
                    .instructions
                    .as_deref()
                    .is_some_and(|text| text.ends_with("Reply to the user in Spanish."))
            );
        }
    }
}
