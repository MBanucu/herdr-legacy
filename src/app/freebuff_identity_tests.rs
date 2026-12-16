//! Consolidated deterministic regression coverage for Freebuff session
//! identity across discovery results, reporter/OSC hints, `/new` pending
//! state, persistence, and restore.
//!
//! The fixtures use synthetic chat ids and `AppState::test_new()` /
//! `Workspace::test_new()`, so no PTYs, live Freebuff process, or user config
//! are required.

use std::time::{Duration, Instant};

use crate::agent_resume::{
    persisted_session_from_launch_args, plan, session_ref_from_snapshot, AgentSessionRef,
    PersistedAgentSession,
};
use crate::app::state::{AppState, Mode};
use crate::detect::{Agent, AgentState, ProgramStatus};
use crate::events::AppEvent;
use crate::layout::PaneId;
use crate::persist::SessionSnapshot;
use crate::terminal::{TerminalId, TerminalRuntimeRegistry};
use crate::workspace::Workspace;

fn freebuff_state() -> (AppState, PaneId, TerminalId) {
    let mut state = AppState::test_new();
    state.toast_config.delay_seconds = 0;
    state
        .workspaces
        .push(Workspace::test_new("freebuff-identity"));
    state.ensure_test_terminals();
    state.active = Some(0);
    state.selected = 0;
    state.mode = Mode::Terminal;
    let pane_id = state.workspaces[0].tabs[0].root_pane;
    let terminal_id = state.workspaces[0].tabs[0].panes[&pane_id]
        .attached_terminal_id
        .clone();
    (state, pane_id, terminal_id)
}

fn detect_freebuff(state: &mut AppState, pane_id: PaneId) {
    let now = Instant::now();
    state.handle_app_event(AppEvent::AgentProcessDetected {
        pane_id,
        agent: Agent::Freebuff,
        observed_at: now,
    });
    state.handle_app_event(AppEvent::StateChanged {
        pane_id,
        agent: Some(Agent::Freebuff),
        state: AgentState::Idle,
        visible_blocker: false,
        visible_working: false,
        process_exited: false,
        observed_at: now,
    });
}

fn capture_snapshot(state: &AppState) -> SessionSnapshot {
    crate::persist::capture(
        &state.workspaces,
        &state.terminals,
        &TerminalRuntimeRegistry::new(),
        state.active,
        state.selected,
    )
}

fn captured_freebuff_chat(snapshot: &SessionSnapshot, pane_id: PaneId) -> Option<String> {
    let pane = snapshot.workspaces[0].tabs[0].panes.get(&pane_id.raw())?;
    let session = pane.agent_session.as_ref()?;
    assert_eq!(session.source, "herdr:freebuff");
    assert_eq!(session.agent, "freebuff");
    Some(session.value.clone())
}

fn restored_session_for_snapshot(
    snapshot: &SessionSnapshot,
    pane_id: PaneId,
) -> PersistedAgentSession {
    let pane = &snapshot.workspaces[0].tabs[0].panes[&pane_id.raw()];
    let saved = pane
        .agent_session
        .as_ref()
        .expect("captured Freebuff session");
    session_ref_from_snapshot(&saved.source, &saved.agent, saved.kind, &saved.value)
        .expect("restore Freebuff session")
}

fn reporter_hint(
    state: &mut AppState,
    pane_id: PaneId,
    chat: &AgentSessionRef,
    seq: u64,
    start_source: &str,
) -> bool {
    let updates = state.handle_app_event(AppEvent::AgentSessionReported {
        pane_id,
        source: "herdr:freebuff".into(),
        agent_label: "freebuff".into(),
        seq: Some(seq),
        session_ref: Some(chat.clone()),
        session_start_source: Some(start_source.into()),
    });
    !updates.is_empty()
}

#[test]
fn freebuff_identity_precedence_osc_and_pending_new_golden() {
    let (mut state, pane_id, terminal_id) = freebuff_state();
    detect_freebuff(&mut state, pane_id);
    let chat_a = AgentSessionRef::id("2026-12-15T03-35-05.448Z").unwrap();
    let chat_b = AgentSessionRef::id("2026-12-15T04-00-00.000Z").unwrap();

    state.session_dirty = false;
    assert!(!reporter_hint(&mut state, pane_id, &chat_a, 1, "startup"));
    assert!(!state.session_dirty);
    assert!(state.terminals[&terminal_id]
        .persisted_agent_session
        .is_none());

    let _ = state.handle_app_event(AppEvent::NativeFreebuffSessionResolved {
        pane_id,
        session_ref: Some(chat_a.clone()),
    });
    let terminal = &state.terminals[&terminal_id];
    assert!(state.session_dirty);
    assert!(terminal.hook_authority.is_none());
    assert_eq!(
        terminal
            .persisted_agent_session
            .as_ref()
            .map(|session| session.session_ref.value.as_str()),
        Some(chat_a.value.as_str())
    );
    assert_eq!(
        captured_freebuff_chat(&capture_snapshot(&state), pane_id).as_deref(),
        Some(chat_a.value.as_str())
    );

    state.session_dirty = false;
    assert!(!reporter_hint(&mut state, pane_id, &chat_b, 2, "new"));
    assert!(!state.session_dirty);
    assert_eq!(
        state.terminals[&terminal_id]
            .persisted_agent_session
            .as_ref()
            .map(|session| session.session_ref.value.as_str()),
        Some(chat_a.value.as_str())
    );

    state.session_dirty = false;
    let _ = state.handle_app_event(AppEvent::NativeFreebuffSessionResolved {
        pane_id,
        session_ref: None,
    });
    assert!(state.session_dirty);
    let terminal = &state.terminals[&terminal_id];
    assert!(terminal.persisted_agent_session.is_none());
    assert!(terminal.freebuff_new_chat_state().is_pending());

    state.session_dirty = false;
    for (chat, seq) in [(&chat_a, 3), (&chat_b, 4)] {
        assert!(!reporter_hint(&mut state, pane_id, chat, seq, "new"));
        assert!(!state.session_dirty);
        assert!(state.terminals[&terminal_id]
            .persisted_agent_session
            .is_none());
    }
    let pending = capture_snapshot(&state);
    let pane = &pending.workspaces[0].tabs[0].panes[&pane_id.raw()];
    assert!(pane.agent_session.is_none());
    assert!(pane.agent_resume.is_none());
    assert_eq!(captured_freebuff_chat(&pending, pane_id), None);

    let _ = state.handle_app_event(AppEvent::NativeFreebuffSessionResolved {
        pane_id,
        session_ref: Some(chat_b.clone()),
    });
    assert!(!state.terminals[&terminal_id]
        .freebuff_new_chat_state()
        .is_pending());
    let resolved = capture_snapshot(&state);
    assert_eq!(
        captured_freebuff_chat(&resolved, pane_id).as_deref(),
        Some(chat_b.value.as_str())
    );
    let restored = restored_session_for_snapshot(&resolved, pane_id);
    let restore_plan =
        plan(&restored.source, &restored.agent, &restored.session_ref).expect("restore plan");
    assert_eq!(
        restore_plan.argv,
        vec!["freebuff", "--continue", chat_b.value.as_str()]
    );

    // OSC 7501 status is state/agent reporting only. It never creates,
    // switches, or clears the stored chat id, even when cleared.
    state.session_dirty = false;
    let now = Instant::now();
    let _ = state.handle_app_event(AppEvent::ProgramStatusChanged {
        pane_id,
        status: Some(ProgramStatus {
            state: AgentState::Blocked,
            agent: Some(Agent::Freebuff),
        }),
        observed_at: now,
    });
    let terminal = &state.terminals[&terminal_id];
    assert_eq!(terminal.state, AgentState::Blocked);
    assert!(terminal.hook_authority.is_none());
    assert_eq!(
        terminal
            .persisted_agent_session
            .as_ref()
            .map(|session| session.session_ref.value.as_str()),
        Some(chat_b.value.as_str())
    );
    assert!(!state.session_dirty);
    assert_eq!(
        captured_freebuff_chat(&capture_snapshot(&state), pane_id).as_deref(),
        Some(chat_b.value.as_str())
    );

    let _ = state.handle_app_event(AppEvent::ProgramStatusChanged {
        pane_id,
        status: None,
        observed_at: now + Duration::from_millis(1),
    });
    let terminal = &state.terminals[&terminal_id];
    assert!(terminal.hook_authority.is_none());
    assert_eq!(
        terminal
            .persisted_agent_session
            .as_ref()
            .map(|session| session.session_ref.value.as_str()),
        Some(chat_b.value.as_str()),
        "clearing OSC 7501 status must not clear Freebuff chat identity"
    );
    assert!(!state.session_dirty);
    assert_eq!(
        captured_freebuff_chat(&capture_snapshot(&state), pane_id).as_deref(),
        Some(chat_b.value.as_str())
    );
}

#[test]
fn freebuff_identity_snapshot_restore_and_launch_seed_round_trip_is_provisional() {
    let (mut state, pane_id, _) = freebuff_state();
    detect_freebuff(&mut state, pane_id);
    let chat = AgentSessionRef::id("2026-12-15T03-35-05.448Z").unwrap();
    let _ = state.handle_app_event(AppEvent::NativeFreebuffSessionResolved {
        pane_id,
        session_ref: Some(chat.clone()),
    });

    let snapshot = capture_snapshot(&state);
    let json = serde_json::to_value(&snapshot).expect("serialize snapshot");
    let restored_snapshot: SessionSnapshot =
        serde_json::from_value(json).expect("deserialize snapshot");
    let restored = restored_session_for_snapshot(&restored_snapshot, pane_id);
    assert_eq!(restored.session_ref, chat);
    assert_eq!(restored.source, "herdr:freebuff");
    assert_eq!(restored.agent, "freebuff");
    let restore_plan =
        plan(&restored.source, &restored.agent, &restored.session_ref).expect("restore plan");
    assert_eq!(
        restore_plan.argv,
        vec!["freebuff", "--continue", chat.value.as_str()]
    );

    for args in [
        vec!["--continue".to_string(), chat.value.clone()],
        vec![format!("--continue={}", chat.value)],
    ] {
        let seeded = persisted_session_from_launch_args(Agent::Freebuff, &args)
            .expect("launch seed should use the shared parser");
        assert_eq!(seeded, restored);
    }
    assert!(persisted_session_from_launch_args(
        Agent::Freebuff,
        &["--continue".to_string(), "bad\nid".to_string()],
    )
    .is_none());

    // A stored id is usable for restore, but it stays provisional in live
    // state: conflicting reporter hints cannot switch it, and native evidence
    // owns replacement or `/new` clear.
    let (mut restored_state, restored_pane, restored_terminal) = freebuff_state();
    detect_freebuff(&mut restored_state, restored_pane);
    restored_state
        .terminals
        .get_mut(&restored_terminal)
        .unwrap()
        .set_persisted_agent_session(restored.clone());
    assert_eq!(
        captured_freebuff_chat(&capture_snapshot(&restored_state), restored_pane).as_deref(),
        Some(chat.value.as_str())
    );
    let conflict = AgentSessionRef::id("conflict-chat").unwrap();
    assert!(!reporter_hint(
        &mut restored_state,
        restored_pane,
        &conflict,
        1,
        "new"
    ));
    assert_eq!(
        restored_state.terminals[&restored_terminal]
            .persisted_agent_session
            .as_ref()
            .map(|session| session.session_ref.value.as_str()),
        Some(chat.value.as_str())
    );
    let _ = restored_state.handle_app_event(AppEvent::NativeFreebuffSessionResolved {
        pane_id: restored_pane,
        session_ref: None,
    });
    assert!(restored_state.terminals[&restored_terminal]
        .freebuff_new_chat_state()
        .is_pending());
    assert!(captured_freebuff_chat(&capture_snapshot(&restored_state), restored_pane).is_none());
    assert!(!reporter_hint(
        &mut restored_state,
        restored_pane,
        &chat,
        2,
        "startup"
    ));
    assert!(restored_state.terminals[&restored_terminal]
        .persisted_agent_session
        .is_none());

    // An explicit `--continue` launch is also provisional and is confirmed or
    // cleared only by native resolution.
    let (mut launched, launched_pane, launched_terminal) = freebuff_state();
    detect_freebuff(&mut launched, launched_pane);
    let seed = persisted_session_from_launch_args(
        Agent::Freebuff,
        &[format!("--continue={}", chat.value)],
    )
    .expect("launch seed");
    launched
        .terminals
        .get_mut(&launched_terminal)
        .unwrap()
        .set_managed_agent_launch_session(seed);
    assert_eq!(
        captured_freebuff_chat(&capture_snapshot(&launched), launched_pane).as_deref(),
        Some(chat.value.as_str())
    );
    assert!(!reporter_hint(
        &mut launched,
        launched_pane,
        &conflict,
        3,
        "new"
    ));
    let _ = launched.handle_app_event(AppEvent::NativeFreebuffSessionResolved {
        pane_id: launched_pane,
        session_ref: Some(chat.clone()),
    });
    assert_eq!(
        captured_freebuff_chat(&capture_snapshot(&launched), launched_pane).as_deref(),
        Some(chat.value.as_str())
    );
    let _ = launched.handle_app_event(AppEvent::NativeFreebuffSessionResolved {
        pane_id: launched_pane,
        session_ref: None,
    });
    assert!(captured_freebuff_chat(&capture_snapshot(&launched), launched_pane).is_none());
    assert!(!reporter_hint(
        &mut launched,
        launched_pane,
        &chat,
        4,
        "startup"
    ));
}
