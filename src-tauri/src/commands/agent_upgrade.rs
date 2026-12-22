use super::agents::find_agent_executable;
use crate::database::Database;
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, OnceLock},
};
use tauri::{AppHandle, Emitter, State};

include!("agent_upgrade_core.rs");

fn execute_upgrade(
    strategy: UpgradeStrategy,
    proxy: &crate::network_proxy::ResolvedNetworkProxy,
    cancel: &AtomicBool,
    timeout: Duration,
    emit: impl Fn(&str, &str),
) -> Result<(Option<i32>, bool), String> {
    run_upgrade(
        strategy,
        |command| crate::network_proxy::apply_proxy_to_command(command, proxy),
        cancel,
        timeout,
        emit,
    )
}

#[tauri::command]
pub async fn get_agent_upgrade_plan(
    agent_id: String,
    executable_path: Option<String>,
) -> Result<AgentUpgradePlan, String> {
    // Caller path is display context only; execution always resolves the live CLI again.
    tauri::async_runtime::spawn_blocking(move || {
        let path = find_agent_executable(&agent_id)
            .or_else(|_| executable_path.ok_or("Agent executable unavailable".to_string()))?;
        strategies(&agent_id, &path)
    })
    .await
    .map_err(|e| e.to_string())?
}
struct RunningUpgrade {
    run_id: String,
    cancel: Arc<AtomicBool>,
}
static RUNS: OnceLock<Mutex<HashMap<String, RunningUpgrade>>> = OnceLock::new();
fn runs() -> &'static Mutex<HashMap<String, RunningUpgrade>> {
    RUNS.get_or_init(Mutex::default)
}
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpgradeStart {
    run_id: String,
}
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct UpgradeLog<'a> {
    run_id: &'a str,
    agent_id: &'a str,
    stream: &'a str,
    chunk: &'a str,
}
#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct UpgradeFinished<'a> {
    run_id: &'a str,
    agent_id: &'a str,
    status: &'a str,
    exit_code: Option<i32>,
    error: Option<String>,
}

#[tauri::command]
pub async fn start_agent_upgrade(
    agent_id: String,
    strategy_id: String,
    app: AppHandle,
    database: State<'_, Arc<Database>>,
) -> Result<UpgradeStart, String> {
    let proxy = super::network_proxy::load_resolved_proxy(&database)?;
    let run_id = format!("upgrade-{:032x}", rand::random::<u128>());
    let cancel = Arc::new(AtomicBool::new(false));
    {
        let mut tasks = runs().lock().map_err(|e| e.to_string())?;
        if tasks.contains_key(&agent_id) {
            return Err("An upgrade is already running for this agent".into());
        }
        if agent_definition(&agent_id).is_none() {
            return Err("Unsupported agent".into());
        }
        tasks.insert(
            agent_id.clone(),
            RunningUpgrade {
                run_id: run_id.clone(),
                cancel: cancel.clone(),
            },
        );
    }
    let result = UpgradeStart {
        run_id: run_id.clone(),
    };
    tauri::async_runtime::spawn_blocking(move || {
        let outcome = (|| {
            let path = find_agent_executable(&agent_id)?;
            let plan = strategies(&agent_id, &path)?;
            let strategy = plan
                .strategies
                .into_iter()
                .find(|s| s.id == strategy_id && s.available)
                .ok_or("Upgrade strategy unavailable".to_string())?;
            execute_upgrade(
                strategy,
                &proxy,
                &cancel,
                Duration::from_secs(300),
                |stream, chunk| {
                    let _ = app.emit(
                        "agent-upgrade:log",
                        UpgradeLog {
                            run_id: &run_id,
                            agent_id: &agent_id,
                            stream,
                            chunk,
                        },
                    );
                },
            )
        })();
        let (status, exit_code, error) = match outcome {
            Ok((code, _)) if cancel.load(Ordering::SeqCst) => ("cancelled", code, None),
            Ok((code, true)) => (
                "failed",
                code,
                Some("Upgrade timed out after 5 minutes".into()),
            ),
            Ok((Some(0), false)) => ("succeeded", Some(0), None),
            Ok((code, _)) => (
                "failed",
                code,
                Some("Upgrade process exited unsuccessfully".into()),
            ),
            Err(error) => (
                if cancel.load(Ordering::SeqCst) {
                    "cancelled"
                } else {
                    "failed"
                },
                None,
                Some(error),
            ),
        };
        // Keep reservation through log draining; finish event is the last event of this run.
        if let Ok(mut tasks) = runs().lock() {
            tasks.remove(&agent_id);
        }
        let _ = app.emit(
            "agent-upgrade:finished",
            UpgradeFinished {
                run_id: &run_id,
                agent_id: &agent_id,
                status,
                exit_code,
                error,
            },
        );
    });
    Ok(result)
}
#[tauri::command]
pub fn cancel_agent_upgrade(agent_id: String, run_id: String) -> Result<(), String> {
    let tasks = runs().lock().map_err(|e| e.to_string())?;
    let task = tasks
        .get(&agent_id)
        .filter(|t| t.run_id == run_id)
        .ok_or("Upgrade is no longer running".to_string())?;
    task.cancel.store(true, Ordering::SeqCst);
    Ok(())
}
#[cfg(all(test, windows))]
mod execution_tests {
    use super::*;
    fn fixture(script: &str) -> UpgradeStrategy {
        UpgradeStrategy {
            id: "fixture".into(),
            source_kind: InstallSourceKind::Native,
            command_preview: String::new(),
            matched: false,
            available: true,
            runner: "powershell.exe".into(),
            args: [
                "-NoLogo",
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                script,
            ]
            .iter()
            .map(|s| (*s).into())
            .collect(),
        }
    }
    fn proxy() -> crate::network_proxy::ResolvedNetworkProxy {
        crate::network_proxy::resolve_network_proxy(&crate::network_proxy::NetworkProxySettings {
            mode: "disabled".into(),
            ..Default::default()
        })
        .unwrap()
    }
    #[test]
    fn streams_both_pipes_and_preserves_exit_code_without_an_installer() {
        let output = Mutex::new(Vec::new());
        let result = execute_upgrade(fixture("[Console]::OutputEncoding = [System.Text.Encoding]::UTF8; [Console]::Out.WriteLine('stdout-ok'); [Console]::Error.WriteLine('stderr-ok'); exit 7"), &proxy(), &AtomicBool::new(false), Duration::from_secs(10), |s, c| output.lock().unwrap().push((s.to_owned(), c.to_owned()))).unwrap();
        assert_eq!(result, (Some(7), false));
        let output = output.into_inner().unwrap();
        assert!(output
            .iter()
            .any(|(s, c)| s == "stdout" && c.contains("stdout-ok")));
        assert!(output
            .iter()
            .any(|(s, c)| s == "stderr" && c.contains("stderr-ok")));
    }
    #[test]
    fn timeout_and_cancellation_terminate_the_process() {
        let started = Instant::now();
        let result = execute_upgrade(
            fixture("Start-Sleep -Seconds 30"),
            &proxy(),
            &AtomicBool::new(false),
            Duration::from_millis(150),
            |_, _| {},
        )
        .unwrap();
        assert!(result.1);
        assert!(started.elapsed() < Duration::from_secs(10));
        let cancel = Arc::new(AtomicBool::new(false));
        let signal = cancel.clone();
        std::thread::spawn(move || {
            std::thread::sleep(Duration::from_millis(150));
            signal.store(true, Ordering::SeqCst);
        });
        let result = execute_upgrade(
            fixture("Start-Sleep -Seconds 30"),
            &proxy(),
            &cancel,
            Duration::from_secs(10),
            |_, _| {},
        )
        .unwrap();
        assert!(!result.1);
        assert_ne!(result.0, Some(0));
    }
}
