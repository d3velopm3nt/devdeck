//! Native admission and quiescence. No Tauri, database or platform dependencies.
//! A stopped plugin has no leases. Detached work must inherit a lease; a timeout
//! closes admission but is never reported as completed work.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::sync::{Arc, Condvar, Mutex, OnceLock};
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Snapshot {
    pub id: String,
    pub enabled: bool,
    pub status: String,
    pub active: usize,
    pub generation: u64,
    pub error: Option<String>,
}

struct State {
    enabled: bool,
    active: usize,
    generation: u64,
    error: Option<String>,
}
struct Slot {
    id: String,
    state: Mutex<State>,
    changed: Condvar,
}

impl Slot {
    fn snapshot(&self, state: &State) -> Snapshot {
        let status = if !state.enabled && state.active > 0 {
            "stopping"
        } else if state.enabled && state.error.is_some() {
            "failed"
        } else if state.enabled {
            "running"
        } else {
            "stopped"
        };
        Snapshot {
            id: self.id.clone(),
            enabled: state.enabled,
            status: status.into(),
            active: state.active,
            generation: state.generation,
            error: state.error.clone(),
        }
    }
}

pub struct Registry {
    slots: BTreeMap<String, Arc<Slot>>,
}

impl Registry {
    pub fn new(entries: impl IntoIterator<Item = (String, bool)>) -> Self {
        Self {
            slots: entries
                .into_iter()
                .map(|(id, enabled)| {
                    (
                        id.clone(),
                        Arc::new(Slot {
                            id,
                            state: Mutex::new(State {
                                enabled,
                                active: 0,
                                generation: 0,
                                error: None,
                            }),
                            changed: Condvar::new(),
                        }),
                    )
                })
                .collect(),
        }
    }

    fn slot(&self, id: &str) -> Result<&Arc<Slot>, String> {
        self.slots
            .get(id)
            .ok_or_else(|| format!("Unknown native plugin: {id}"))
    }

    pub fn enter(&self, id: &str) -> Result<Lease, String> {
        let slot = self.slot(id)?;
        let mut state = slot.state.lock().unwrap_or_else(|p| p.into_inner());
        if !state.enabled || state.error.is_some() {
            return Err(format!("Plugin {id} is stopped, stopping or unavailable"));
        }
        state.active += 1;
        Ok(Lease {
            slot: slot.clone(),
            generation: state.generation,
        })
    }

    /// Park a worker without polling or touching feature data while disabled.
    pub fn wait_enter(&self, id: &str) -> Result<Lease, String> {
        let slot = self.slot(id)?;
        let mut state = slot.state.lock().unwrap_or_else(|p| p.into_inner());
        while !state.enabled || state.error.is_some() {
            state = slot.changed.wait(state).unwrap_or_else(|p| p.into_inner());
        }
        state.active += 1;
        Ok(Lease {
            slot: slot.clone(),
            generation: state.generation,
        })
    }

    pub fn enable(&self, id: &str) -> Result<Snapshot, String> {
        let slot = self.slot(id)?;
        let mut state = slot.state.lock().unwrap_or_else(|p| p.into_inner());
        if (!state.enabled || state.error.is_some()) && state.active > 0 {
            return Err(format!(
                "{id} is still stopping ({} native tasks)",
                state.active
            ));
        }
        if !state.enabled || state.error.is_some() {
            state.generation += 1;
        }
        state.enabled = true;
        state.error = None;
        slot.changed.notify_all();
        Ok(slot.snapshot(&state))
    }

    pub fn close(&self, id: &str) -> Result<Snapshot, String> {
        let slot = self.slot(id)?;
        let mut state = slot.state.lock().unwrap_or_else(|p| p.into_inner());
        state.enabled = false;
        slot.changed.notify_all();
        Ok(slot.snapshot(&state))
    }

    pub fn fail(&self, id: &str, error: String) {
        if let Ok(slot) = self.slot(id) {
            slot.state.lock().unwrap_or_else(|p| p.into_inner()).error = Some(error);
            slot.changed.notify_all();
        }
    }

    pub fn snapshot(&self, id: &str) -> Result<Snapshot, String> {
        let slot = self.slot(id)?;
        let state = slot.state.lock().unwrap_or_else(|p| p.into_inner());
        Ok(slot.snapshot(&state))
    }

    pub fn snapshots(&self) -> Vec<Snapshot> {
        self.slots
            .keys()
            .filter_map(|id| self.snapshot(id).ok())
            .collect()
    }

    pub fn wait_stopped(&self, id: &str, timeout: Duration) -> Result<Snapshot, String> {
        let slot = self.slot(id)?;
        let deadline = Instant::now() + timeout;
        let mut state = slot.state.lock().unwrap_or_else(|p| p.into_inner());
        while !state.enabled && state.active > 0 {
            let Some(remaining) = deadline.checked_duration_since(Instant::now()) else {
                break;
            };
            let result = slot
                .changed
                .wait_timeout(state, remaining)
                .unwrap_or_else(|p| p.into_inner());
            state = result.0;
            if result.1.timed_out() {
                break;
            }
        }
        Ok(slot.snapshot(&state))
    }
}

pub struct Lease {
    slot: Arc<Slot>,
    generation: u64,
}

impl Lease {
    pub fn cancelled(&self) -> bool {
        let state = self.slot.state.lock().unwrap_or_else(|p| p.into_inner());
        !state.enabled || state.error.is_some() || state.generation != self.generation
    }

    /// Returns true on cancellation; wakes immediately when admission closes.
    pub fn wait_cancelled(&self, duration: Duration) -> bool {
        let state = self.slot.state.lock().unwrap_or_else(|p| p.into_inner());
        let (state, _) = self
            .slot
            .changed
            .wait_timeout_while(state, duration, |s| {
                s.enabled && s.error.is_none() && s.generation == self.generation
            })
            .unwrap_or_else(|p| p.into_inner());
        !state.enabled || state.error.is_some() || state.generation != self.generation
    }

    /// Inherit ownership for already-admitted child work, including output pumps.
    pub fn fork(&self) -> Self {
        let mut state = self.slot.state.lock().unwrap_or_else(|p| p.into_inner());
        state.active += 1;
        Self {
            slot: self.slot.clone(),
            generation: self.generation,
        }
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let mut state = self.slot.state.lock().unwrap_or_else(|p| p.into_inner());
        if std::thread::panicking() {
            state
                .error
                .get_or_insert_with(|| "A native task panicked; stop and retry the plugin".into());
        }
        state.active -= 1;
        self.slot.changed.notify_all();
    }
}

static GLOBAL: OnceLock<Arc<Registry>> = OnceLock::new();

thread_local! { static OWNER: std::cell::Cell<Option<&'static str>> = const { std::cell::Cell::new(None) }; }
pub struct OwnerScope {
    previous: Option<&'static str>,
    _thread: std::marker::PhantomData<std::rc::Rc<()>>,
}
pub fn owner_scope(owner: &'static str) -> OwnerScope {
    OwnerScope {
        previous: OWNER.with(|slot| slot.replace(Some(owner))),
        _thread: std::marker::PhantomData,
    }
}
pub fn current_owner() -> Option<&'static str> {
    OWNER.with(|slot| slot.get())
}
impl Drop for OwnerScope {
    fn drop(&mut self) {
        OWNER.with(|slot| slot.set(self.previous));
    }
}

pub fn install(registry: Arc<Registry>) -> Result<(), String> {
    GLOBAL
        .set(registry)
        .map_err(|_| "Native plugin registry is already installed".into())
}

pub fn global() -> Result<&'static Arc<Registry>, String> {
    GLOBAL
        .get()
        .ok_or_else(|| "Native plugin registry is not installed".into())
}

pub fn enter(id: &str) -> Result<Lease, String> {
    // Standalone unit tests exercise engines without booting a desktop host.
    #[cfg(test)]
    if GLOBAL.get().is_none() {
        return Registry::new([(id.into(), true)]).enter(id);
    }
    global()?.enter(id)
}

pub fn enabled(id: &str) -> bool {
    #[cfg(test)]
    if GLOBAL.get().is_none() {
        return true;
    }
    global()
        .and_then(|r| r.snapshot(id))
        .is_ok_and(|s| s.enabled && s.error.is_none())
}

/// Workers retain no lease while parked. A panic faults that plugin until Retry.
pub fn spawn(owner: &'static str, work: impl Fn(&Lease) + Send + 'static) {
    std::thread::spawn(move || loop {
        let Ok(registry) = global() else { return };
        let Ok(lease) = registry.wait_enter(owner) else {
            return;
        };
        if std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| work(&lease))).is_err() {
            registry.fail(
                owner,
                "Native background worker panicked; stop and retry the plugin".into(),
            );
        }
        // A callback that returns early (e.g. screenshots folder absent) must not spin.
        lease.wait_cancelled(Duration::from_secs(1));
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    fn registry() -> Arc<Registry> {
        Arc::new(Registry::new([("test.feature".into(), true)]))
    }

    #[test]
    fn closing_fences_admission_and_waits_for_every_child() {
        let r = registry();
        let parent = r.enter("test.feature").unwrap();
        let child = parent.fork();
        assert_eq!(r.close("test.feature").unwrap().status, "stopping");
        assert!(r.enter("test.feature").is_err());
        assert!(parent.cancelled());
        drop(parent);
        assert_eq!(
            r.wait_stopped("test.feature", Duration::ZERO)
                .unwrap()
                .active,
            1
        );
        assert!(r.enable("test.feature").is_err());
        drop(child);
        assert_eq!(
            r.wait_stopped("test.feature", Duration::ZERO)
                .unwrap()
                .status,
            "stopped"
        );
        assert_eq!(r.enable("test.feature").unwrap().generation, 1);
    }

    #[test]
    fn stop_interrupts_long_sleeps_and_dormant_workers_resume() {
        let r = registry();
        let lease = r.enter("test.feature").unwrap();
        let (tx, rx) = std::sync::mpsc::channel();
        let worker = std::thread::spawn(move || {
            tx.send(lease.wait_cancelled(Duration::from_secs(30)))
                .unwrap();
        });
        r.close("test.feature").unwrap();
        assert!(rx.recv_timeout(Duration::from_secs(1)).unwrap());
        worker.join().unwrap();
        let r2 = r.clone();
        let (tx, rx) = std::sync::mpsc::channel();
        let parked = std::thread::spawn(move || {
            let lease = r2.wait_enter("test.feature").unwrap();
            tx.send(lease.cancelled()).unwrap();
        });
        assert!(rx.recv_timeout(Duration::from_millis(20)).is_err());
        r.enable("test.feature").unwrap();
        assert!(!rx.recv_timeout(Duration::from_secs(1)).unwrap());
        parked.join().unwrap();
    }

    #[test]
    fn timeout_does_not_claim_completion_and_other_plugins_are_independent() {
        let r = Registry::new([("test.first".into(), true), ("test.second".into(), true)]);
        let lease = r.enter("test.first").unwrap();
        r.close("test.first").unwrap();
        assert_eq!(
            r.wait_stopped("test.first", Duration::from_millis(5))
                .unwrap()
                .status,
            "stopping"
        );
        assert!(r.enter("test.second").is_ok());
        drop(lease);
        assert_eq!(r.snapshot("test.first").unwrap().status, "stopped");
        assert!(r.enter("unknown").is_err());
    }

    #[test]
    fn faulted_workers_require_explicit_retry() {
        let r = registry();
        r.fail("test.feature", "fixture panic".into());
        assert!(r.enter("test.feature").is_err());
        assert_eq!(r.snapshot("test.feature").unwrap().status, "failed");
        r.enable("test.feature").unwrap();
        assert!(r.enter("test.feature").is_ok());
    }

    #[test]
    fn native_child_panic_faults_admission_and_owner_context_is_scoped() {
        let registry = registry();
        let lease = registry.enter("test.feature").unwrap();
        let child = std::thread::spawn(move || {
            let _lease = lease;
            panic!("fixture child panic");
        });
        assert!(child.join().is_err());
        assert_eq!(registry.snapshot("test.feature").unwrap().status, "failed");
        assert!(registry.enter("test.feature").is_err());
        assert_eq!(current_owner(), None);
        {
            let _scope = owner_scope("test.first");
            assert_eq!(current_owner(), Some("test.first"));
            {
                let _nested = owner_scope("test.second");
                assert_eq!(current_owner(), Some("test.second"));
            }
            assert_eq!(current_owner(), Some("test.first"));
        }
        assert_eq!(current_owner(), None);
    }
}
