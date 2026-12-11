//! §10.1 Degraded-operation health snapshot, worker capability/protocol gates, storage reserve
//! checks, backup vs. restore-drill audit, and schema upgrade safety.

use std::collections::BTreeMap;
use std::path::Path;
use std::process::Command;

use cognitive_contracts::ops::{
    BackupHealthView, NodeHealthView, SystemHealthSnapshot, WorkerRegistration,
    ACTIVE_PROTOCOL_VERSION, NO_LLM_CAPABILITY, SYSTEM2_CAPABILITY,
};
use cognitive_contracts::{sha256_hex, ContractError, LeasedTask};
use rusqlite::{params, OptionalExtension};

use crate::DurableStore;

const STALE_SAMPLE_AGE_MS: i64 = 60_000;

impl DurableStore {
    pub fn set_storage_thresholds(&mut self, soft_reserve_bytes: u64, hard_floor_bytes: u64) {
        self.soft_reserve_bytes = soft_reserve_bytes;
        self.hard_floor_bytes = hard_floor_bytes;
    }

    /// Injects simulated free disk bytes (or `None` to query the live filesystem) for §10.1 tests.
    pub fn set_simulated_free_storage_bytes(&mut self, bytes: Option<u64>) {
        self.simulated_free_bytes = bytes;
    }

    pub fn current_free_storage_bytes(&self) -> u64 {
        if let Some(sim) = self.simulated_free_bytes {
            return sim;
        }
        probe_fs_free_bytes(&self.db_path).unwrap_or(u64::MAX / 2)
    }

    /// Blocks durable commits when free storage breaches `hard_floor_bytes`, withholding ack (§10.1).
    pub(crate) fn ensure_storage_writable(&self) -> Result<(), ContractError> {
        let free = self.current_free_storage_bytes();
        if free < self.hard_floor_bytes {
            return Err(ContractError::Storage(format!(
                "storage_reserve_exhausted: free_bytes={free} below hard_floor_bytes={}",
                self.hard_floor_bytes
            )));
        }
        Ok(())
    }

    pub fn current_schema_version(&self) -> Result<i64, ContractError> {
        self.conn
            .query_row(
                "SELECT COALESCE(MAX(version), 0) FROM schema_migrations",
                [],
                |r| r.get(0),
            )
            .map_err(|e| ContractError::Storage(e.to_string()))
    }

    /// Executes an upgrade migration after saving an online pre-upgrade backup snapshot.
    /// On failure, rolls back partial SQL, pauses execution, retains the snapshot, and records
    /// the failed version so operator health tooling surfaces it (§10.1).
    pub fn apply_upgrade_with_snapshot(
        &mut self,
        version: i64,
        name: &str,
        migration_sql: &str,
        snapshot_dest: &Path,
        now_ms: i64,
    ) -> Result<(), ContractError> {
        self.record_verified_backup(snapshot_dest, now_ms)?;

        let tx_res = (|| -> Result<(), String> {
            let tx = self.conn.transaction().map_err(|e| e.to_string())?;
            tx.execute_batch(migration_sql).map_err(|e| e.to_string())?;
            tx.execute(
                "INSERT INTO schema_migrations (version, name, applied_at_ms)
                 VALUES (?1, ?2, ?3)",
                params![version, name, now_ms],
            )
            .map_err(|e| e.to_string())?;
            tx.commit().map_err(|e| e.to_string())?;
            Ok(())
        })();

        match tx_res {
            Ok(()) => {
                let _ = self.conn.execute(
                    "DELETE FROM migration_failures WHERE version = ?1",
                    params![version],
                );
                Ok(())
            }
            Err(err_msg) => {
                let pause_reason = format!("migration_v{version}_failed: {err_msg}");
                let _ = self.set_global_pause(true, Some(&pause_reason), now_ms);
                let _ = self.conn.execute(
                    "INSERT OR REPLACE INTO migration_failures (version, error_text, recorded_at_ms)
                     VALUES (?1, ?2, ?3)",
                    params![version, err_msg, now_ms],
                );
                Err(ContractError::Storage(pause_reason))
            }
        }
    }

    /// Records a consistent SQLite backup timestamp + SHA-256 separately from restore drills (§10.1).
    pub fn record_verified_backup(
        &mut self,
        dest: &Path,
        now_ms: i64,
    ) -> Result<String, ContractError> {
        self.backup_to_file(dest)?;
        let bytes = std::fs::read(dest)
            .map_err(|e| ContractError::Storage(format!("read backup for sha256: {e}")))?;
        let digest = sha256_hex(&bytes);
        self.conn
            .execute(
                "UPDATE backup_audit
                 SET last_backup_at_ms = ?1,
                     last_backup_path = ?2,
                     last_backup_sha256 = ?3
                 WHERE singleton_id = 1",
                params![now_ms, dest.to_string_lossy().as_ref(), digest],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        Ok(digest)
    }

    /// Records a verified restore drill separately from the newest backup timestamp (§10.1).
    pub fn record_restore_drill(
        &mut self,
        restored_copy_path: &Path,
        note: &str,
        now_ms: i64,
    ) -> Result<i64, ContractError> {
        let probe = DurableStore::open(restored_copy_path)?;
        let task_count: i64 = probe
            .conn
            .query_row("SELECT COUNT(*) FROM tasks", [], |r| r.get(0))
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        self.conn
            .execute(
                "UPDATE backup_audit
                 SET last_restore_drill_at_ms = ?1,
                     last_restore_drill_note = ?2
                 WHERE singleton_id = 1",
                params![now_ms, format!("{note} (verified_tasks={task_count})")],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        Ok(task_count)
    }

    /// Registers or refreshes a worker's capabilities, model health, storage, and protocol version.
    /// Incompatible protocol versions stay visible in health snapshots while dispatch is halted (§10.1).
    pub fn register_worker_heartbeat(
        &mut self,
        reg: &WorkerRegistration,
        now_ms: i64,
    ) -> Result<NodeHealthView, ContractError> {
        self.ensure_worker_not_revoked(&reg.worker_id)?;
        let compatible = reg.protocol_version == ACTIVE_PROTOCOL_VERSION;
        let compatibility_reason = if compatible {
            None
        } else {
            Some(format!(
                "protocol_version_mismatch(worker={},controller={})",
                reg.protocol_version, ACTIVE_PROTOCOL_VERSION
            ))
        };
        let caps_json = serde_json::to_string(&reg.capabilities)
            .map_err(|e| ContractError::Serialization(e.to_string()))?;
        let expires_at = now_ms + reg.heartbeat_ttl_ms.max(1_000);

        self.conn
            .execute(
                "INSERT INTO worker_nodes (
                    worker_id, protocol_version, compatible, compatibility_reason,
                    capabilities_json, model_ready, suspended_reason, free_storage_bytes,
                    sampled_at_ms, last_contact_ms, heartbeat_expires_at_ms
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)
                 ON CONFLICT(worker_id) DO UPDATE SET
                    protocol_version = excluded.protocol_version,
                    compatible = excluded.compatible,
                    compatibility_reason = excluded.compatibility_reason,
                    capabilities_json = excluded.capabilities_json,
                    model_ready = excluded.model_ready,
                    suspended_reason = excluded.suspended_reason,
                    free_storage_bytes = excluded.free_storage_bytes,
                    sampled_at_ms = excluded.sampled_at_ms,
                    last_contact_ms = excluded.last_contact_ms,
                    heartbeat_expires_at_ms = excluded.heartbeat_expires_at_ms",
                params![
                    reg.worker_id,
                    i64::from(reg.protocol_version),
                    i32::from(compatible),
                    compatibility_reason,
                    caps_json,
                    i32::from(reg.model_ready),
                    reg.suspended_reason,
                    reg.free_storage_bytes as i64,
                    reg.sampled_at_ms,
                    now_ms,
                    expires_at,
                ],
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        Ok(NodeHealthView {
            node_id: reg.worker_id.clone(),
            role: "workstation_worker".to_string(),
            reachable: true,
            active_protocol_version: reg.protocol_version,
            protocol_compatible: compatible,
            compatibility_reason,
            capabilities: reg.capabilities.clone(),
            model_ready: reg.model_ready,
            suspended_reason: reg.suspended_reason.clone(),
            free_storage_bytes: reg.free_storage_bytes,
            sampled_at_ms: reg.sampled_at_ms,
            sample_stale: now_ms.saturating_sub(reg.sampled_at_ms) > STALE_SAMPLE_AGE_MS,
            last_contact_ms: now_ms,
            heartbeat_expires_at_ms: Some(expires_at),
        })
    }

    /// Capability- and protocol-gated lease claim (§10.1) — the single authoritative
    /// admission contract for every production lease claim (H-01). The live HTTP claim
    /// endpoint and the in-process controller both route through here, so authorization is
    /// revalidated at the effect boundary on every claim, not just at registration.
    /// Refuses dispatch if the worker has not registered an active heartbeat, has an incompatible
    /// protocol version, has a stale heartbeat, or (unless it is a No-LLM worker, M-12) has
    /// `model_ready == false`; a worker whose capabilities do not satisfy the next eligible
    /// task's `required_capability` receives no lease (`Ok(None)`).
    pub fn claim_next_task_for_registered_worker(
        &mut self,
        worker_id: &str,
        lease_duration_ms: i64,
        now_ms: i64,
    ) -> Result<Option<LeasedTask>, ContractError> {
        self.ensure_worker_not_revoked(worker_id)?;
        let row: Option<(i32, Option<String>, String, i32, Option<String>, i64)> = self
            .conn
            .query_row(
                "SELECT compatible, compatibility_reason, capabilities_json, model_ready,
                        suspended_reason, heartbeat_expires_at_ms
                 FROM worker_nodes
                 WHERE worker_id = ?1",
                params![worker_id],
                |r| {
                    Ok((
                        r.get(0)?,
                        r.get(1)?,
                        r.get(2)?,
                        r.get(3)?,
                        r.get(4)?,
                        r.get(5)?,
                    ))
                },
            )
            .optional()
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        let Some((compatible, compat_reason, caps_json, model_ready, suspended_reason, expires_at)) =
            row
        else {
            return Err(ContractError::PolicyDenied {
                reason: format!("worker '{worker_id}' must register capabilities before leasing"),
            });
        };

        if compatible == 0 {
            return Err(ContractError::PolicyDenied {
                reason: compat_reason
                    .unwrap_or_else(|| "incompatible_worker_protocol".to_string()),
            });
        }
        if now_ms > expires_at {
            return Err(ContractError::PolicyDenied {
                reason: format!(
                    "worker '{worker_id}' heartbeat expired; re-register capabilities before leasing"
                ),
            });
        }
        let caps: Vec<String> = serde_json::from_str(&caps_json)
            .map_err(|e| ContractError::Serialization(e.to_string()))?;

        // M-12: a No-LLM worker reports `model_ready == false` by design (neural inference
        // is intentionally disabled), so the model gate must not block it. It stays eligible
        // for tasks it can satisfy classically; execution still fails closed (capability-gap
        // detection) if a leased task turns out to need neural inference.
        let is_no_llm = caps.iter().any(|c| c == NO_LLM_CAPABILITY);
        if model_ready == 0 && !is_no_llm {
            return Err(ContractError::PolicyDenied {
                reason: suspended_reason
                    .unwrap_or_else(|| "worker_model_not_ready".to_string()),
            });
        }

        // Ensure next eligible task's required_capability is among the worker's capabilities.
        self.expire_stale_leases(now_ms)?;
        let next_req_cap: Option<String> = self
            .conn
            .query_row(
                "SELECT required_capability
                 FROM tasks
                 WHERE status IN ('queued', 'retry_wait')
                   AND task_id NOT GLOB 'task-briefing-*'
                   AND next_eligible_at_ms <= ?1
                 ORDER BY next_eligible_at_ms ASC, created_at_ms ASC
                 LIMIT 1",
                params![now_ms],
                |r| r.get(0),
            )
            .optional()
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        if let Some(req_cap) = next_req_cap {
            let satisfied = caps.iter().any(|c| c == &req_cap)
                || (is_no_llm && req_cap == SYSTEM2_CAPABILITY);
            if !satisfied {
                return Ok(None);
            }
        }

        self.claim_next_task(worker_id, lease_duration_ms, now_ms)
    }

    /// Produces the read-only §10.1 health snapshot usable by both CLI and Dashboard with inference disabled.
    pub fn health_snapshot(&self, now_ms: i64) -> Result<SystemHealthSnapshot, ContractError> {
        let schema_version = self.current_schema_version()?;
        let failed_mig: Option<(i64, String)> = self
            .conn
            .query_row(
                "SELECT version, error_text
                 FROM migration_failures
                 ORDER BY recorded_at_ms DESC
                 LIMIT 1",
                [],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        let pause_reason = self.global_pause_reason()?;
        let free_bytes = self.current_free_storage_bytes();
        let optional_indexing_paused = free_bytes < self.soft_reserve_bytes;
        let storage_reserve_reason = if free_bytes < self.hard_floor_bytes {
            Some(format!(
                "critical_storage_floor_breached(free={}B < hard_floor={}B)",
                free_bytes, self.hard_floor_bytes
            ))
        } else if optional_indexing_paused {
            Some(format!(
                "storage_approaching_reserve_optional_indexing_paused(free={}B < reserve={}B)",
                free_bytes, self.soft_reserve_bytes
            ))
        } else {
            None
        };

        let mut queued_by_capability = BTreeMap::new();
        {
            let mut stmt = self
                .conn
                .prepare(
                    "SELECT required_capability, COUNT(*)
                     FROM tasks
                     WHERE status IN ('queued', 'retry_wait')
                     GROUP BY required_capability",
                )
                .map_err(|e| ContractError::Storage(e.to_string()))?;
            let rows = stmt
                .query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?)))
                .map_err(|e| ContractError::Storage(e.to_string()))?;
            for row in rows {
                let (cap, count) = row.map_err(|e| ContractError::Storage(e.to_string()))?;
                queued_by_capability.insert(cap, count as usize);
            }
        }

        let backup = self
            .conn
            .query_row(
                "SELECT last_backup_at_ms, last_backup_path, last_backup_sha256,
                        last_restore_drill_at_ms, last_restore_drill_note
                 FROM backup_audit WHERE singleton_id = 1",
                [],
                |r| {
                    Ok(BackupHealthView {
                        last_backup_at_ms: r.get(0)?,
                        last_backup_path: r.get(1)?,
                        last_backup_sha256: r.get(2)?,
                        last_restore_drill_at_ms: r.get(3)?,
                        last_restore_drill_note: r.get(4)?,
                    })
                },
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        let mut nodes = vec![NodeHealthView {
            node_id: "controller-local".to_string(),
            role: "persistent_controller".to_string(),
            reachable: true,
            active_protocol_version: ACTIVE_PROTOCOL_VERSION,
            protocol_compatible: true,
            compatibility_reason: None,
            capabilities: vec![
                "system0.policy".to_string(),
                "memory.sqlite_fts5".to_string(),
                "inbox.offline_capture".to_string(),
                "review.queue".to_string(),
            ],
            model_ready: false,
            suspended_reason: if optional_indexing_paused {
                storage_reserve_reason.clone()
            } else {
                Some("system1_local_model_disabled_system0_active".to_string())
            },
            free_storage_bytes: free_bytes,
            sampled_at_ms: now_ms,
            sample_stale: false,
            last_contact_ms: now_ms,
            heartbeat_expires_at_ms: None,
        }];

        let mut stmt = self
            .conn
            .prepare(
                "SELECT worker_id, protocol_version, compatible, compatibility_reason,
                        capabilities_json, model_ready, suspended_reason, free_storage_bytes,
                        sampled_at_ms, last_contact_ms, heartbeat_expires_at_ms
                 FROM worker_nodes
                 ORDER BY worker_id ASC",
            )
            .map_err(|e| ContractError::Storage(e.to_string()))?;
        let worker_rows = stmt
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i32>(2)?,
                    r.get::<_, Option<String>>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, i32>(5)?,
                    r.get::<_, Option<String>>(6)?,
                    r.get::<_, i64>(7)?,
                    r.get::<_, i64>(8)?,
                    r.get::<_, i64>(9)?,
                    r.get::<_, i64>(10)?,
                ))
            })
            .map_err(|e| ContractError::Storage(e.to_string()))?;

        for row in worker_rows {
            let (
                worker_id,
                proto,
                compat,
                compat_reason,
                caps_json,
                model_ready,
                susp_reason,
                w_free,
                sampled_at,
                last_contact,
                hb_exp,
            ) = row.map_err(|e| ContractError::Storage(e.to_string()))?;

            let reachable = now_ms <= hb_exp;
            let effective_suspended = if !reachable {
                Some("workstation_offline_heartbeat_expired".to_string())
            } else {
                susp_reason
            };
            let caps: Vec<String> = serde_json::from_str(&caps_json).unwrap_or_default();

            nodes.push(NodeHealthView {
                node_id: worker_id,
                role: "workstation_worker".to_string(),
                reachable,
                active_protocol_version: proto as u32,
                protocol_compatible: compat != 0,
                compatibility_reason: compat_reason,
                capabilities: caps,
                model_ready: reachable && model_ready != 0,
                suspended_reason: effective_suspended,
                free_storage_bytes: w_free.max(0) as u64,
                sampled_at_ms: sampled_at,
                sample_stale: !reachable || now_ms.saturating_sub(sampled_at) > STALE_SAMPLE_AGE_MS,
                last_contact_ms: last_contact,
                heartbeat_expires_at_ms: Some(hb_exp),
            });
        }

        Ok(SystemHealthSnapshot {
            generated_at_ms: now_ms,
            controller_protocol_version: ACTIVE_PROTOCOL_VERSION,
            schema_version,
            failed_migration_version: failed_mig.as_ref().map(|m| m.0),
            failed_migration_reason: failed_mig.map(|m| m.1),
            global_pause_active: pause_reason.is_some(),
            global_pause_reason: pause_reason,
            optional_indexing_paused,
            storage_reserve_reason,
            queued_by_capability,
            backup,
            nodes,
        })
    }
}

fn probe_fs_free_bytes(path: &Path) -> Option<u64> {
    let target = if path.exists() {
        path
    } else {
        path.parent().unwrap_or_else(|| Path::new("."))
    };
    let out = Command::new("df")
        .arg("-PB1")
        .arg(target)
        .output()
        .ok()?;
    if !out.status.success() {
        return None;
    }
    let text = String::from_utf8_lossy(&out.stdout);
    let data_line = text.lines().nth(1)?;
    let avail_col = data_line.split_whitespace().nth(3)?;
    avail_col.parse::<u64>().ok()
}
