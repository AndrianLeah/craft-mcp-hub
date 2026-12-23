//! Taking up a newer version of the engine's program.

use super::*;

impl Server {
    /// Keeps the engine's program up to date: fetches a newer one in the background while the engine
    /// keeps running, then restarts the engine on it once no session is connected. The engine keeps
    /// the library it had open.
    pub(super) fn update_loop(self: Arc<Self>) {
        let Some(update) = self.common.spec.update.clone() else { return };
        let timing = self.common.spec.update_timing;
        thread::sleep(timing.grace);
        // The start of the engine a newer program came after: that one runs the old program.
        let mut outdated: Option<u64> = None;
        while !self.common.stopping.load(Ordering::Relaxed) {
            if outdated.is_none() {
                match update() {
                    Ok(true) => {
                        self.common.log.write("A newer version of the engine's program was installed; the engine restarts on it once no session is connected");
                        outdated = Some(lock(&self.shared.engine).generation);
                    }
                    Ok(false) => {}
                    Err(why) => self.common.log.write(&format!("Could not update the engine's program (the current one keeps working): {why}")),
                }
            }
            if outdated.is_some_and(|start| self.take_up_update(start)) {
                outdated = None;
            }
            thread::sleep(if outdated.is_some() { timing.idle_check } else { timing.every });
        }
    }

    /// Has the engine run its updated program, unless a session is connected. Returns whether it
    /// does, or will from its next start: `outdated` is the last start on the program before.
    fn take_up_update(&self, outdated: u64) -> bool {
        let shared = &self.shared;
        // Not while an idle stop or a library change has the engine; and decided with it held, as a
        // session may have arrived meanwhile.
        let _one_at_a_time = lock(&shared.switch_gate);
        let updated = {
            let engine = lock(&shared.engine);
            // Stopped and started again since, or about to be by the next request.
            let updated = engine.generation > outdated || engine.state == EngineState::Idle;
            if !updated && (shared.sessions() > 0 || shared.in_flight() > 0) {
                return false;
            }
            updated
        };
        if updated {
            self.common.log.write("The updated program needs no restart: the engine has started since, or starts on the next request");
            return true;
        }
        self.common.log.write("Restarting the engine on the updated program");
        match shared.restart_engine(shared.gone("was started again on a newer version of its program")) {
            Ok(()) => self.common.log.write("The engine runs the updated program"),
            Err(why) => self.common.log.write(&format!("The engine did not restart on the updated program: {why}")),
        }
        true
    }
}
