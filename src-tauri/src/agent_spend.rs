//! The agents' token use and billing for the API-key budget (#1713): the runs the dispatcher
//! recorded in its state folder (`gitoodo_core::agent_spend`) and, per agent, whether its login
//! here is billed by key or by subscription. Runs on worker machines come with the machine and
//! the billing of the login there, and the worker machines with their logins' billing (#1859).
//! The app prices and projects them (`src/core/apiBudget.ts`); nothing here asks the network.

use crate::error::CmdError;
use gitoodo_core::agent::cleanup::Homes;
use gitoodo_core::agent_spend::billing::AgentBillingInfo;
use gitoodo_core::agent_spend::{self, MachineBilling, RunSpend};
use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct AgentSpendReply {
    /// The recorded runs, oldest first.
    pub runs: Vec<RunSpend>,
    /// Each agent's billing on this computer.
    pub billing: Vec<AgentBillingInfo>,
    /// The worker machines the dispatcher uses, with their logins' billing (#1859).
    pub machines: Vec<MachineBilling>,
}

/// The recorded runs since `since` (unix milliseconds) and each agent's detected billing.
#[tauri::command]
pub async fn agent_spend(since: i64) -> Result<AgentSpendReply, CmdError> {
    tokio::task::spawn_blocking(move || {
        let dir =
            gitoodo_core::paths::state_dir().map_err(|err| CmdError::Store(err.to_string()))?;
        let ledger = agent_spend::load(&dir);
        let mut runs = ledger.runs;
        runs.retain(|r| r.at >= since);
        let billing = agent_spend::billing::detect_all(&Homes::from_env());
        Ok(AgentSpendReply {
            runs,
            billing,
            machines: ledger.machines,
        })
    })
    .await
    .map_err(|err| CmdError::Store(err.to_string()))?
}
