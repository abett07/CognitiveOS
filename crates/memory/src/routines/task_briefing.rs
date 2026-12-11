//! Owner-activated, local-only task queue summary. Each phase holds the
//! SQLite write reservation through its receipt; ordinary workers never
//! acquire these tasks. All times come from the controller.
use super::{
    check_definition_version, invalid, json, next_run_within, parse_cron, routine_next_run_ms,
    storage, RoutineBudget, RoutineTrigger, RoutineView, TzInfo,
};
use crate::DurableStore;
use cognitive_contracts::{sha256_hex, ContractError};
use rusqlite::{params, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};
use crate::sync_assistant::in_quiet_hours;
use cognitive_contracts::SubmitGoalRequest;

#[derive(Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TaskBriefingActivation {
    pub expected_version: i64,
    pub scope: String,
    pub quiet_start_hour: u8,
    pub quiet_end_hour: u8,
}

impl DurableStore {
    pub fn activate_task_briefing(
        &mut self,
        id: &str,
        grant: &TaskBriefingActivation,
        now: i64,
    ) -> Result<RoutineView, ContractError> {
        self.ensure_storage_writable()?;
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate)
            .map_err(storage)?;
        let r = self.get_routine(id)?;
        check_definition_version(Some(grant.expected_version), r.version)?;
        if r.scope != grant.scope || r.owner != "owner" || r.state != "tested"
            || !r.definition_complete || !r.fixture_test_passed
            || !matches!(r.trigger, Some(RoutineTrigger::Schedule { .. }))
            || r.allowed_sources.as_slice() != ["tasks"] || !r.requires_approval_for.is_empty()
            || r.expected_output.as_deref() != Some("local_task_briefing_v1")
            || r.approval_boundary.as_deref() != Some("read-only tasks; local notification only")
            || r.budget.max_actions_per_run < 1 || grant.quiet_start_hour > 23
            || grant.quiet_end_hour > 23
        {
            return Err(invalid("task briefing requires a tested, scoped local notification definition and valid quiet hours".into()));
        }
        // Older view readers use defaults for malformed JSON. A grant must
        // use the actual persisted approval list and budgets.
        let (approval_json, budget_json): (String, String) = tx.query_row(
            "SELECT requires_approval_for,budget_json FROM routines WHERE routine_id=?1",
            [id], |row| Ok((row.get(0)?, row.get(1)?)),
        ).map_err(storage)?;
        if serde_json::from_str::<Vec<String>>(&approval_json).ok() != Some(Vec::new())
            || serde_json::from_str::<RoutineBudget>(&budget_json).ok().as_ref() != Some(&r.budget)
        {
            return Err(invalid("invalid stored approval or budget".into()));
        }
        let due = routine_next_run_ms(&r.definition(), now)?;
        let authority = sha256_hex(json(&("local_task_briefing_v1", id, r.definition(), grant)).as_bytes());
        tx.execute("INSERT INTO routine_task_briefings(routine_id,version,scope,quiet_start,quiet_end,authority_sha256)
            VALUES (?1,?2,?3,?4,?5,?6)", params![id, r.version, r.scope, grant.quiet_start_hour, grant.quiet_end_hour, authority])
            .map_err(storage)?;
        tx.execute("UPDATE routines SET state='scheduled',next_run_ms=?2,updated_at_ms=?3
            WHERE routine_id=?1", params![id, due, now]).map_err(storage)?;
        let view = self.get_routine(id)?;
        tx.commit().map_err(storage)?;
        Ok(view)
    }

    pub fn tick_task_briefings(&mut self, now: i64) -> Result<(), ContractError> {
        self.ensure_storage_writable()?;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(storage)?;
        let paused: bool = tx.query_row("SELECT global_pause FROM system_control WHERE singleton_id=1",
            [], |row| row.get(0)).map_err(storage)?;
        if paused {
            return Ok(());
        }

        Self::queue_due_task_briefings(&tx, now)?;
        Self::deliver_ready_task_briefings(&tx, now)?;
        tx.commit().map_err(storage)
    }

    fn queue_due_task_briefings(tx: &Transaction<'_>, now: i64) -> Result<(), ContractError> {
        let mut stmt = tx.prepare("SELECT r.routine_id,r.version,r.scope,r.next_run_ms,r.schedule,
                r.timezone,r.missed_execution_policy,a.authority_sha256
            FROM routines r JOIN routine_task_briefings a USING(routine_id,version,scope)
            WHERE r.state='scheduled' AND r.fixture_test_passed=1 AND r.next_run_ms<=?1
              AND NOT EXISTS (SELECT 1 FROM routine_runs u WHERE u.routine_id=r.routine_id
                  AND u.eligible_ms IS NOT NULL AND u.state='queued')
            ORDER BY r.next_run_ms,r.routine_id LIMIT 8").map_err(storage)?;
        let due = stmt.query_map([now], |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?,
            r.get::<_, String>(2)?, r.get::<_, i64>(3)?, r.get::<_, String>(4)?,
            r.get::<_, String>(5)?, r.get::<_, String>(6)?, r.get::<_, String>(7)?))).map_err(storage)?
            .collect::<Result<Vec<_>, _>>().map_err(storage)?;
        drop(stmt);
        for (id, version, scope, instant, schedule, zone, policy, authority) in due {
            let digest = sha256_hex(json(&(&id, version, &scope, instant)).as_bytes());
            let run = format!("run-briefing-{digest}");
            let late = now.saturating_sub(instant) >= 60_000;
            let missed = late && policy == "report";
            let note = if missed {
                "Missed schedule; report only"
            } else if late {
                "Queued one catch-up briefing"
            } else {
                "Queued local briefing"
            };
            let task = format!("task-briefing-{digest}");
            let inserted = tx.execute("INSERT INTO routine_runs(run_id,routine_id,trigger,state,
                started_at_ms,created_at_ms,outcome_note,definition_version,occurrence_scope,due_ms,
                eligible_ms,finished_at_ms,authority_sha256) VALUES (?1,?2,'scheduled',?3,?4,?4,?5,?6,?7,?8,?9,?10,?11)
                ON CONFLICT(routine_id,definition_version,occurrence_scope,due_ms)
                WHERE due_ms IS NOT NULL DO NOTHING",
                params![run, id, if missed { "failed" } else { "queued" }, now, note, version, scope, instant,
                    (!missed).then_some(now), missed.then_some(now), authority]).map_err(storage)?;
            if inserted == 1 && !missed {
                let req = SubmitGoalRequest { request_id: format!("routine-briefing:{digest}"),
                    owner: "owner".into(), scope, goal_kind: "local_task_briefing_v1".into(),
                    input_ref: run.clone(), input_bytes: run.as_bytes().to_vec(), priority: 50 };
                Self::insert_queued_goal(tx, &req, &format!("goal-briefing-{digest}"), &task,
                    &format!("evt-briefing-{digest}"), now)?;
                tx.execute("UPDATE tasks SET required_capability='controller.local_task_briefing',
                    status_reason='awaiting_local_briefing' WHERE task_id=?1", [&task]).map_err(storage)?;
                tx.execute("UPDATE routine_runs SET task_id=?2 WHERE run_id=?1",
                    params![run, task]).map_err(storage)?;
            }
            let cron = parse_cron(&schedule).map_err(invalid)?;
            let tz = TzInfo::load(&zone).map_err(invalid)?;
            // A Gregorian leap-day schedule can span eight years across a
            // non-leap century. Advance from this tick to coalesce backlog.
            let next = next_run_within(&cron, &tz, now, 8 * 366 * 24 * 60);
            tx.execute("UPDATE routines SET next_run_ms=?2 WHERE routine_id=?1",
                params![id, next]).map_err(storage)?;
        }
        Ok(())
    }

    fn deliver_ready_task_briefings(tx: &Transaction<'_>, now: i64) -> Result<(), ContractError> {
        let mut stmt = tx.prepare("SELECT u.run_id,r.routine_id,r.scope,r.timezone,
                a.quiet_start,a.quiet_end,json_extract(r.budget_json,'$.max_runs_per_day'),
                CASE WHEN r.missed_execution_policy='catch_up' AND r.next_run_ms<=?1 THEN r.schedule END
            FROM routine_runs u JOIN routines r USING(routine_id)
            JOIN routine_task_briefings a ON a.routine_id=r.routine_id AND a.version=r.version
                AND a.scope=r.scope AND a.authority_sha256=u.authority_sha256
            JOIN tasks t ON t.task_id=u.task_id AND t.status='queued' AND t.scope=r.scope
            JOIN goals g ON g.goal_id=t.goal_id AND g.status='active' AND g.scope=r.scope
            WHERE u.state='queued' AND u.eligible_ms<=?1 AND r.state='scheduled'
                AND r.fixture_test_passed=1 AND u.definition_version=r.version AND u.occurrence_scope=r.scope
            ORDER BY u.eligible_ms,u.run_id LIMIT 8").map_err(storage)?;
        let pending = stmt.query_map([now], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?,
            r.get::<_, String>(2)?, r.get::<_, String>(3)?, r.get::<_, u8>(4)?,
            r.get::<_, u8>(5)?, r.get::<_, i64>(6)?, r.get::<_, Option<String>>(7)?))).map_err(storage)?
            .collect::<Result<Vec<_>, _>>().map_err(storage)?;
        drop(stmt);
        for (run, id, scope, zone, start, end, limit, overdue_schedule) in pending {
            let tz = TzInfo::load(&zone).map_err(invalid)?;
            let secs = now.div_euclid(1000);
            if in_quiet_hours(tz.utc_to_civil(secs).hour as u8, start, end) {
                // Check again at the next local minute, including at DST transitions.
                tx.execute("UPDATE routine_runs SET eligible_ms=?2,outcome_note='Deferred during quiet hours'
                    WHERE run_id=?1", params![run, (now.div_euclid(60_000) + 1) * 60_000]).map_err(storage)?;
                continue;
            }
            let day = (secs + i64::from(tz.offset_at(secs))).div_euclid(86_400);
            let midnight = tz.start_of_local_day_ms(day).ok_or_else(|| invalid("invalid local day".into()))?;
            let used: i64 = tx.query_row("SELECT count(*) FROM routine_runs WHERE routine_id=?1
                AND finished_at_ms>=?2 AND notification_id IS NOT NULL", params![id, midnight],
                |r| r.get(0)).map_err(storage)?;
            if used >= limit {
                tx.execute("UPDATE routine_runs SET state='failed',finished_at_ms=?2,eligible_ms=NULL,
                    outcome_note='Daily delivery budget exhausted' WHERE run_id=?1", params![run, now]).map_err(storage)?;
                continue;
            }
            let count: i64 = tx.query_row("SELECT count(*) FROM (SELECT 1 FROM tasks
                WHERE scope=?1 AND status='queued' AND task_id NOT GLOB 'task-briefing-*' LIMIT 101)",
                [&scope], |r| r.get(0)).map_err(storage)?;
            let count = if count > 100 { "100+".into() } else { count.to_string() };
            let notification = format!("notif-{run}");
            tx.execute("INSERT INTO notifications(notification_id,scope,title,body,status,
                quiet_start_hour,quiet_end_hour,created_at_ms)
                VALUES (?1,?2,'Task queue briefing',?3,'delivered',?4,?5,?6)",
                params![notification, scope, format!("Queued tasks in this scope: {count}"), start, end, now])
                .map_err(storage)?;
            tx.execute("UPDATE routine_runs SET state='succeeded',finished_at_ms=?2,eligible_ms=NULL,
                notification_id=?3,outcome_note='Delivered local notification ' || ?3 WHERE run_id=?1",
                params![run, now, notification]).map_err(storage)?;
            // A delayed catch-up summarizes the queue as of delivery. Fold
            // any further missed ticks into that same receipt.
            if let Some(schedule) = overdue_schedule {
                let cron = parse_cron(&schedule).map_err(invalid)?;
                let next = next_run_within(&cron, &tz, now, 8 * 366 * 24 * 60);
                tx.execute("UPDATE routines SET next_run_ms=?2 WHERE routine_id=?1",
                    params![id, next]).map_err(storage)?;
            }
            tx.execute("UPDATE routines SET last_run_ms=?2 WHERE routine_id=?1",
                params![id, now]).map_err(storage)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::routines::RoutineDefinition;

    const DAY: i64 = 1_780_272_000_000; // 2026-06-01 00:00 UTC

    fn definition() -> RoutineDefinition {
        RoutineDefinition {
            title: "Queued tasks".into(), objective: "Count my queued tasks".into(),
            scope: "personal".into(), owner: "owner".into(),
            trigger: Some(RoutineTrigger::Schedule {
                schedule: "1 0 * * *".into(), timezone: "Etc/UTC".into(),
            }),
            allowed_sources: vec!["tasks".into()],
            approval_boundary: Some("read-only tasks; local notification only".into()),
            expected_output: Some("local_task_briefing_v1".into()),
            budget: RoutineBudget::default(), success_condition: Some("Local receipt".into()),
            stop_condition: Some("One notification".into()), stale_data_policy: "fail".into(),
            missed_execution_policy: "report".into(), requires_approval_for: vec![],
        }
    }

    fn grant() -> TaskBriefingActivation {
        TaskBriefingActivation { expected_version: 1, scope: "personal".into(),
            quiet_start_hour: 22, quiet_end_hour: 1 }
    }

    fn activate(store: &mut DurableStore, def: &RoutineDefinition) -> RoutineView {
        let id = store.create_routine(def, DAY).unwrap().routine_id;
        assert!(store.test_routine(&id, DAY).unwrap().passed);
        store.activate_task_briefing(&id, &grant(), DAY).unwrap()
    }

    fn count(store: &DurableStore, sql: &str) -> i64 {
        store.conn.query_row(sql, [], |r| r.get(0)).unwrap()
    }

    #[test]
    fn deferred_briefing_survives_restart_and_competing_ticks() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("queue.db");
        let mut store = DurableStore::open(&db).unwrap();
        let r = activate(&mut store, &definition());
        let due = r.next_run_ms.unwrap();
        assert_eq!(due, DAY + 60_000);
        store.set_global_pause(true, Some("hold"), due).unwrap();
        store.tick_task_briefings(due).unwrap();
        assert_eq!(count(&store, "SELECT count(*) FROM tasks"), 0);
        store.set_global_pause(false, None, due).unwrap();
        store.tick_task_briefings(due).unwrap();
        assert!(store.claim_next_task("fixture", 30_000, due).unwrap().is_none());
        let today = store.build_today_view("Etc/UTC", due).unwrap();
        assert!(today.scheduled_items.iter().any(|e| e.item_kind == "routine_run"
            && e.reason_shown.contains("quiet hours")));
        for scope in ["personal", "work"] {
            store.submit_goal(&SubmitGoalRequest { request_id: scope.into(), owner: "owner".into(),
                scope: scope.into(), goal_kind: "classify_note".into(), input_ref: "note".into(),
                input_bytes: vec![1], priority: 50 }, due).unwrap();
        }
        drop(store);
        let wake = DAY + 3_600_000;
        let mut store = DurableStore::open(&db).unwrap();
        // A journal failure must roll back even the notification insert.
        store.conn.execute_batch("CREATE TEMP TRIGGER fail_history BEFORE INSERT ON task_history
            BEGIN SELECT RAISE(ABORT,'fixture'); END;").unwrap();
        assert!(store.tick_task_briefings(wake).is_err());
        assert_eq!(count(&store, "SELECT count(*) FROM notifications"), 0);
        assert_eq!(count(&store, "SELECT count(*) FROM routine_runs WHERE state='queued'"), 1);
        drop(store);
        let barrier = std::sync::Arc::new(std::sync::Barrier::new(2));
        std::thread::scope(|threads| {
            for _ in 0..2 {
                let mut store = DurableStore::open(&db).unwrap();
                let barrier = barrier.clone();
                threads.spawn(move || {
                    barrier.wait();
                    store.tick_task_briefings(wake).unwrap();
                });
            }
        });
        let store = DurableStore::open(&db).unwrap();
        assert_eq!(count(&store, "SELECT count(*) FROM notifications"), 1);
        assert_eq!(count(&store, "SELECT count(*) FROM notifications WHERE scope='personal'
            AND body='Queued tasks in this scope: 1'"), 1);
        assert_eq!(count(&store, "SELECT count(*) FROM routine_runs u JOIN tasks t USING(task_id)
            JOIN goals g USING(goal_id) JOIN notifications n USING(notification_id)
            WHERE u.state='succeeded' AND t.status='completed' AND g.status='completed'
              AND length(u.authority_sha256)=64 AND u.definition_version=1"), 1);
    }

    #[test]
    fn lifecycle_and_owner_cancellation_fence_queued_local_effect() {
        for action in ["pause", "disable", "delete", "edit", "cancel_run", "cancel_task"] {
            let dir = tempfile::tempdir().unwrap();
            let db = dir.path().join("queue.db");
            let mut store = DurableStore::open(&db).unwrap();
            let r = activate(&mut store, &definition());
            let due = r.next_run_ms.unwrap();
            store.tick_task_briefings(due).unwrap();
            let (run, task): (String, String) = store.conn.query_row(
                "SELECT run_id,task_id FROM routine_runs WHERE state='queued'",
                [], |r| Ok((r.get(0)?, r.get(1)?))).unwrap();
            match action {
                "pause" => { store.pause_routine(&r.routine_id, due).unwrap(); }
                "disable" => { store.disable_routine(&r.routine_id, due).unwrap(); }
                "delete" => { store.delete_routine(&r.routine_id, due).unwrap(); }
                "edit" => {
                    let mut changed = definition();
                    changed.scope = "work".into();
                    store.edit_routine(&r.routine_id, &changed, Some(1), due).unwrap();
                    store.test_routine(&r.routine_id, due+1).unwrap();
                    assert!(store.activate_task_briefing(&r.routine_id, &grant(), due+1).is_err());
                }
                "cancel_run" => { store.cancel_routine_run(&r.routine_id, &run, due).unwrap(); }
                _ => { store.cancel_task(&task,"owner", due).unwrap(); }
            }
            drop(store);
            let mut store = DurableStore::open(&db).unwrap();
            let wake = DAY + 3_600_000;
            store.tick_task_briefings(wake).unwrap();
            assert_eq!(count(&store,"SELECT count(*) FROM notifications"), 0,"{action}");
            if action == "pause" {
                store.resume_routine(&r.routine_id, wake).unwrap();
                store.tick_task_briefings(wake).unwrap();
                assert_eq!(count(&store,"SELECT count(*) FROM notifications"), 1);
            } else {
                assert_eq!(count(&store,"SELECT count(*) FROM tasks WHERE status='cancelled'"), 1);
                assert_eq!(count(&store,"SELECT count(*) FROM goals WHERE status='cancelled'"), 1);
                assert_eq!(count(&store,"SELECT count(*) FROM task_history WHERE to_status='cancelled'"), 1);
            }
        }
    }

    #[test]
    fn outage_policy_and_daily_budget_limit_catch_up() {
        let dir = tempfile::tempdir().unwrap();
        let mut store = DurableStore::open(&dir.path().join("queue.db")).unwrap();
        activate(&mut store, &definition());
        let mut def = definition();
        def.title = "One catch-up".into();
        def.missed_execution_policy = "catch_up".into();
        def.budget.max_runs_per_day = 1;
        def.trigger = Some(RoutineTrigger::Schedule { schedule: "* * * * *".into(),
            timezone: "Etc/UTC".into() });
        activate(&mut store, &def);
        let wake = DAY + 3_600_000;
        store.tick_task_briefings(wake).unwrap();
        store.tick_task_briefings(wake).unwrap();
        store.tick_task_briefings(wake + 60_000).unwrap();
        assert_eq!(count(&store,"SELECT count(*) FROM notifications"), 1);
        assert_eq!(count(&store,"SELECT count(*) FROM routine_runs WHERE outcome_note='Missed schedule; report only'"), 1);
        assert_eq!(count(&store,"SELECT count(*) FROM routine_runs WHERE outcome_note='Daily delivery budget exhausted'"), 1);
    }

    #[test]
    fn repeated_dst_hour_produces_two_distinct_scheduled_instants() {
        let dir = tempfile::tempdir().unwrap();
        let db = dir.path().join("fold.db");
        let mut store = DurableStore::open(&db).unwrap();
        let mut def = definition();
        def.trigger = Some(RoutineTrigger::Schedule {
            schedule: "30 1 * * *".into(), timezone: "America/Chicago".into(),
        });
        let first = 1_793_514_600_000; // 2026-11-01 06:30 UTC
        let before = first - 60_000;
        let id = store.create_routine(&def, before).unwrap().routine_id;
        store.test_routine(&id, before).unwrap();
        let activation = TaskBriefingActivation { quiet_start_hour: 0, quiet_end_hour: 0, ..grant() };
        let r = store.activate_task_briefing(&id, &activation, before).unwrap();
        assert_eq!(r.next_run_ms, Some(first));
        store.tick_task_briefings(first).unwrap();
        let second = first + 3_600_000;
        assert_eq!(store.get_routine(&id).unwrap().next_run_ms, Some(second));
        drop(store);
        let mut store = DurableStore::open(&db).unwrap();
        store.tick_task_briefings(second).unwrap();
        store.tick_task_briefings(second).unwrap();
        assert_eq!(count(&store, "SELECT count(DISTINCT due_ms) FROM routine_runs
            WHERE notification_id IS NOT NULL"), 2);
    }

}
