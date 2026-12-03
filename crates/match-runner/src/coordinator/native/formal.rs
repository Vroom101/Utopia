use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};

use super::{Adapter, BoundFile, Native, Status, error, raw_sha, string};
use super::super::Checkpoint;
use crate::Result;

pub(super) const PLAN: &str = "9d690106c34b9f1aec2d513df1e77278b098471c538d3947ea7170f06bc3097c";
const ARM: &str = "43c2456f181a0c080a58dd87de92c4a5fab4852f3f563bf4d77f37a6ecdb0558";
const REPLAY_IMAGE: &str = "f35a07b448a8e811dcacd0cceda392b06b2537080bc5c7c171bc301fdf8e75b0";
const MAX_WALL_SECONDS: u64 = 5 * 60 * 60;

#[cfg(test)]
const SYNTHETIC_EPOCH: u32 = 3900000778;
#[cfg(test)]
const SYNTHETIC_PLAN: &str = "bce59f268a4f5aaecfb7463aa5e6f4e61fc1bb8da6169e29a27cc71f3bad2a53";
#[cfg(test)]
const SYNTHETIC_ARM: &str = "640ee30c3ccc2705b7b9e80850606258e5ff165b805ea85d45fec243244c3a2e";

fn claim_scope(native: &Native) -> (&str, &str, &str) {
    #[cfg(test)]
    if native.plan.epoch == SYNTHETIC_EPOCH && native.plan.sha256 == SYNTHETIC_PLAN {
        return ("SYNTHETIC_FORMAL_TEST_ONLY", SYNTHETIC_PLAN, SYNTHETIC_ARM);
    }
    let _ = native;
    ("OWNER_APPROVED_FORMAL_DEVELOPMENT_EXECUTION", PLAN, ARM)
}

pub fn unauthorized() -> crate::RunnerError {
    error("FORMAL_EXECUTION_NOT_AUTHORIZED", "explicit owner approval bound to this run and image is required")
}

pub(super) struct Authorization {
    file: BoundFile,
    register: BoundFile,
    root: PathBuf,
    dispatch_end: SystemTime,
    expiry: SystemTime,
}

impl Authorization {
    pub(super) fn load(native: &Native, root: &Path, file: &Path) -> Result<Self> {
        let file = file.canonicalize().map_err(|_| unauthorized())?;
        let bytes = fs::read(&file).map_err(|_| unauthorized())?;
        let claim = canonical_codec::parse_json(&bytes).map_err(|_| unauthorized())?;
        let approval = |field| claim[field].as_u64().ok_or_else(unauthorized);
        let from = approval("notBeforeUnixSeconds")?;
        let end = approval("dispatchDeadlineUnixSeconds")?;
        let until = approval("expiresAtUnixSeconds")?;
        let at = |seconds| UNIX_EPOCH.checked_add(Duration::from_secs(seconds)).ok_or_else(unauthorized);
        let (decision, plan, arm) = claim_scope(native);
        let register_path = PathBuf::from(string(&native.spec, "executionIdentityRegisterPath").map_err(|_| unauthorized())?);
        if !register_path.is_absolute() {
            return Err(unauthorized());
        }
        let register = BoundFile {
            sha: raw_sha(&fs::read(&register_path).map_err(|_| unauthorized())?),
            path: register_path,
        };
        if claim != json!({
            "decision": decision,
            "planSha256": plan,
            "armRootSha256": arm,
            "specRawSha256": native.spec_file.sha,
            "coordinatorExecutableSha256": raw_sha(&fs::read(std::env::current_exe()?)?),
            "executionIdentityRegisterSha256": register.sha,
            "runDirectory": root.to_str().ok_or_else(unauthorized)?,
            "workers": 2,
            "notBeforeUnixSeconds": from,
            "dispatchDeadlineUnixSeconds": end,
            "expiresAtUnixSeconds": until,
        }) || !(from < end && end < until && until - from <= MAX_WALL_SECONDS)
            || SystemTime::now() < at(from)?
        {
            return Err(unauthorized());
        }
        let authorization = Self {
            file: BoundFile { path: file, sha: raw_sha(&bytes) },
            register,
            root: root.to_owned(), dispatch_end: at(end)?, expiry: at(until)?,
        };
        authorization.remaining(false)?;
        Ok(authorization)
    }

    pub(super) fn remaining(&self, dispatch: bool) -> Result<Duration> {
        self.remaining_at(dispatch, SystemTime::now())
    }

    fn remaining_at(&self, dispatch: bool, now: SystemTime) -> Result<Duration> {
        self.file.read().map_err(|_| unauthorized())?;
        self.register.read().map_err(|_| unauthorized())?;
        let cutoff = if dispatch { self.dispatch_end } else { self.expiry };
        cutoff.duration_since(now).ok().filter(|remaining| !remaining.is_zero()).ok_or_else(unauthorized)
    }

    pub(super) fn digest(&self) -> &str {
        &self.file.sha
    }

    pub(super) fn register_digest(&self) -> &str {
        &self.register.sha
    }

    pub(super) fn inherit(&self, command: &mut std::process::Command) {
        command.env("AGENTCAPITAL_FORMAL_APPROVAL", &self.file.path)
            .env("AGENTCAPITAL_FORMAL_ROOT", &self.root);
    }
}

#[cfg(test)]
mod tests;

impl Native {
    pub fn validate_formal(&self) -> Result<()> {
        let (_, plan, arm) = claim_scope(self);
        let epoch = if plan == PLAN { 777001 } else { self.plan.epoch };
        if !cfg!(feature = "delivered-capture")
            || self.plan.purpose != "FORMAL_DEVELOPMENT" || self.plan.epoch != epoch
            || self.plan.sha256 != plan || self.keys.len() != 432
            || self.plan.arm("ordinary").map(|arm| arm.root_sha256.as_str()) != Some(arm)
            || self.verifier.sha != REPLAY_IMAGE
            || string(&self.spec, "armRootSha256")? != arm || string(&self.spec, "epoch")? != epoch.to_string()
        {
            return Err(error("COORDINATOR_BINDING", "formal plan, arm, epoch, or worker verifier identity differs"));
        }
        Ok(())
    }

    pub fn authorize_formal(mut self, root: &Path, approval: &Path) -> Result<Self> {
        self.validate_formal()?;
        self.authorization = Some(Authorization::load(&self, root, approval)?);
        Ok(self)
    }

    pub fn run_formal(&self, root: &Path) -> Result<(BTreeMap<String, Status>, Value)> {
        self.run_formal_with(root, self, |_, _, _| false)
    }

    pub fn reconcile_formal(&self, root: &Path, key: &str, reason: &str, record: &str) -> Result<()> {
        self.reconcile_formal_with(root, self, key, reason, record)
    }

    fn reconcile_formal_with(&self, root: &Path, adapter: &impl Adapter, key: &str,
        reason: &str, record: &str) -> Result<()> {
        self.formal_approval_at(root)?.remaining(true)?;
        self.open(root, 2)?.reconcile(adapter, key, reason, record)
    }

    fn run_formal_with(&self, root: &Path, adapter: &impl Adapter,
        checkpoint: impl Fn(&str, u8, Checkpoint) -> bool + Sync) -> Result<(BTreeMap<String, Status>, Value)> {
        self.formal_approval_at(root)?.remaining(false)?;
        self.formal_preflight(root)?;
        let coordinator = self.open(root, 2)?;
        let statuses = coordinator.run(adapter, checkpoint)?;
        let seal = self.export_sealed(&coordinator, root)?;
        Ok((statuses, seal))
    }

    fn formal_approval_at(&self, root: &Path) -> Result<&Authorization> {
        self.authorization.as_ref().filter(|approval| approval.root == root).ok_or_else(unauthorized)
    }

    pub(super) fn execution_mode(&self) -> &'static str {
        if claim_scope(self).1 == PLAN { "FORMAL_NATIVE" } else { "SYNTHETIC_FORMAL_TEST_ONLY" }
    }

    pub(super) fn require_native_mode(&self) -> Result<()> {
        if self.execution_mode() == "SYNTHETIC_FORMAL_TEST_ONLY" {
            return Err(unauthorized());
        }
        Ok(())
    }

    pub(super) fn launch_limit(&self, dispatch: bool) -> Result<Duration> {
        if self.qualification_plan() {
            return Ok(Duration::from_secs(180));
        }
        self.authorization.as_ref().ok_or_else(unauthorized)?.remaining(dispatch)
            .map(|remaining| remaining.min(Duration::from_secs(180)))
    }

    pub fn formal_preflight(&self, root: &Path) -> Result<Value> {
        self.validate_formal()?;
        let resources = self.preflight(root, 2)?;
        if resources["physicalAvailableBytes"].as_u64().is_none_or(|bytes| bytes < 768 << 20) {
            return Err(error("RESOURCE_INTERRUPTED", "formal preflight needs 768 MiB available physical memory"));
        }
        Ok(resources)
    }
}
