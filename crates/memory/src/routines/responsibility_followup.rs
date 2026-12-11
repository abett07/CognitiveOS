//! Fixed local read + local notification. The owner grants one exact
//! definition revision; no inference, worker lease or external action.
use super::{check_definition_version, invalid, json, routine_next_run_ms, storage,
    validate_definition, ResponsibilityView, RoutineBudget, RoutineTrigger, TzInfo};
use crate::{sync_assistant::in_quiet_hours, DurableStore};
use cognitive_contracts::{sha256_hex, ContractError};
use rusqlite::{params, Transaction, TransactionBehavior};
use serde::{Deserialize, Serialize};

#[derive(Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ResponsibilityFollowupActivation {
    pub expected_version: i64,
    pub scope: String,
    pub quiet_start_hour: u8,
    pub quiet_end_hour: u8,
}

const RECIPE: &str = "local_overdue_commitment_followup_v1";
const BOUNDARY: &str = "read-only scoped commitments; local notification only";

fn authority(r: &ResponsibilityView, grant: &ResponsibilityFollowupActivation) -> String {
    sha256_hex(json(&(RECIPE, &r.responsibility_id, r.definition(), grant)).as_bytes())
}

fn eligible_recipe(r: &ResponsibilityView) -> bool {
    r.owner == "owner" && r.definition_complete
        && matches!(r.trigger, Some(RoutineTrigger::Schedule { .. }))
        && r.allowed_sources.as_slice() == ["inbox"]
        && r.expected_output.as_deref() == Some(RECIPE)
        && r.approval_boundary.as_deref() == Some(BOUNDARY)
        && r.requires_approval_for.is_empty()
        && r.budget.max_actions_per_run >= 1 && r.budget.max_runs_per_day >= 1
        && r.budget.max_minutes_per_run >= 1
}

impl DurableStore {
    pub(super) fn followup_wired(&self, r: &ResponsibilityView) -> Result<bool, ContractError> {
        if self.current_schema_version()? < 20 || !matches!(r.state.as_str(), "active" | "paused") {
            return Ok(false);
        }
        self.conn.query_row("SELECT EXISTS(SELECT 1 FROM responsibility_followup_grants
            WHERE responsibility_id=?1 AND version=?2 AND scope=?3)",
            params![r.responsibility_id,r.version,r.scope], |row| row.get(0)).map_err(storage)
    }

    pub fn activate_responsibility_followup(
        &mut self, id: &str, grant: &ResponsibilityFollowupActivation, now: i64,
    ) -> Result<ResponsibilityView, ContractError> {
        self.ensure_storage_writable()?;
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate).map_err(storage)?;
        let r = self.get_responsibility(id)?;
        check_definition_version(Some(grant.expected_version), r.version)?;
        if r.state != "draft" || r.scope != grant.scope || !eligible_recipe(&r)
            || grant.quiet_start_hour > 23 || grant.quiet_end_hour > 23
            || !validate_definition(&r.definition()).is_empty()
        { return Err(invalid("follow-up requires a draft, owner-approved scoped local commitment recipe".into())); }
        let (sources, approvals, budget): (String,String,String) = tx.query_row(
            "SELECT allowed_sources,requires_approval_for,budget_json FROM responsibilities WHERE responsibility_id=?1",
            [id], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?))).map_err(storage)?;
        if serde_json::from_str::<Vec<String>>(&sources).ok().as_ref() != Some(&r.allowed_sources)
            || serde_json::from_str::<Vec<String>>(&approvals).ok() != Some(vec![])
            || serde_json::from_str::<RoutineBudget>(&budget).ok().as_ref() != Some(&r.budget)
        { return Err(invalid("invalid stored follow-up authority".into())); }
        let due = routine_next_run_ms(&r.definition(), now)?;
        tx.execute("INSERT INTO responsibility_followup_grants(responsibility_id,version,scope,quiet_start,quiet_end,authority_sha256) VALUES (?1,?2,?3,?4,?5,?6)",
            params![id,r.version,r.scope,grant.quiet_start_hour,grant.quiet_end_hour,authority(&r,grant)]).map_err(storage)?;
        tx.execute("UPDATE responsibilities SET state='active',next_run_ms=?2,updated_at_ms=?3 WHERE responsibility_id=?1",
            params![id,due,now]).map_err(storage)?;
        let view = self.get_responsibility(id)?;
        tx.commit().map_err(storage)?;
        Ok(view)
    }

    pub fn tick_responsibility_followups(&mut self, now: i64) -> Result<(), ContractError> {
        self.ensure_storage_writable()?;
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Immediate).map_err(storage)?;
        if tx.query_row("SELECT global_pause FROM system_control WHERE singleton_id=1", [], |r| r.get::<_,bool>(0)).map_err(storage)? { return Ok(()); }
        let mut stmt = tx.prepare("SELECT r.responsibility_id,r.version,r.scope,r.next_run_ms,
            g.quiet_start,g.quiet_end,g.authority_sha256
            FROM responsibilities r JOIN responsibility_followup_grants g
              ON g.responsibility_id=r.responsibility_id AND g.version=r.version AND g.scope=r.scope
            WHERE r.state='active' AND r.next_run_ms<=?1 AND g.eligible_after_ms<=?1
            ORDER BY MAX(r.next_run_ms,g.eligible_after_ms),r.responsibility_id LIMIT 8").map_err(storage)?;
        let due = stmt.query_map([now], |r| Ok((r.get::<_,String>(0)?,r.get::<_,i64>(1)?,r.get::<_,String>(2)?,
            r.get::<_,i64>(3)?,r.get::<_,u8>(4)?,r.get::<_,u8>(5)?,r.get::<_,String>(6)?))).map_err(storage)?
            .collect::<Result<Vec<_>,_>>().map_err(storage)?;
        drop(stmt);
        for (id,version,scope,scheduled,start,end,digest) in due {
            let r = self.get_responsibility(&id)?;
            let grant = ResponsibilityFollowupActivation { expected_version:version,scope:scope.clone(),quiet_start_hour:start,quiet_end_hour:end };
            if !eligible_recipe(&r) || authority(&r,&grant)!=digest {
                // Do not let an invalid grant block other eligible responsibilities.
                tx.execute("UPDATE responsibility_followup_grants SET eligible_after_ms=?3
                    WHERE responsibility_id=?1 AND version=?2",params![id,version,i64::MAX]).map_err(storage)?;
                continue;
            }
            let Some(RoutineTrigger::Schedule { timezone,.. }) = &r.trigger else { continue; };
            let tz = TzInfo::load(timezone).map_err(invalid)?;
            let secs = now.div_euclid(1000);
            // Quiet windows defer without producing a notification or receipt.
            if in_quiet_hours(tz.utc_to_civil(secs).hour as u8,start,end) {
                tx.execute("UPDATE responsibility_followup_grants SET eligible_after_ms=?3
                    WHERE responsibility_id=?1 AND version=?2",params![id,version,(now.div_euclid(60_000)+1)*60_000]).map_err(storage)?;
                continue;
            }
            let day = (secs + i64::from(tz.offset_at(secs))).div_euclid(86400);
            let midnight = tz.start_of_local_day_ms(day).ok_or_else(|| invalid("invalid local day".into()))?;
            let used:i64 = tx.query_row("SELECT count(*) FROM responsibility_followup_runs
                WHERE responsibility_id=?1 AND finished_ms>=?2 AND outcome IN ('delivered','no_due')",
                params![id,midnight],|r|r.get(0)).map_err(storage)?;
            let mut count:Option<i64> = None;
            let mut notification:Option<String> = None;
            let outcome = if now.saturating_sub(scheduled)>=60_000 && r.missed_execution_policy=="report" {
                "missed"
            } else if used >= i64::from(r.budget.max_runs_per_day) {
                "budget_exhausted"
            } else {
                let n:i64=tx.query_row("SELECT count(*) FROM (SELECT 1 FROM commitments
                    WHERE scope=?1 AND status='upcoming' AND due_at_ms IS NOT NULL AND due_at_ms<=?2 LIMIT 101)",
                    params![scope,now],|r|r.get(0)).map_err(storage)?;
                count=Some(n);
                if n==0 { "no_due" } else {
                    let notif=format!("notif-followup-{}",sha256_hex(json(&(&id,version,scheduled)).as_bytes()));
                    let label=if n>100 {"100+".into()} else {n.to_string()};
                    tx.execute("INSERT INTO notifications(notification_id,scope,title,body,status,quiet_start_hour,quiet_end_hour,created_at_ms)
                        VALUES(?1,?2,'Overdue commitment follow-up',?3,'delivered',?4,?5,?6)",
                        params![notif,scope,format!("Overdue commitments in this scope: {label}"),start,end,now]).map_err(storage)?;
                    notification=Some(notif);
                    "delivered"
                }
            };
            tx.execute("INSERT INTO responsibility_followup_runs VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
                params![id,version,scope,scheduled,now,outcome,count,notification,digest]).map_err(storage)?;
            let next = routine_next_run_ms(&r.definition(),now)?;
            tx.execute("UPDATE responsibilities SET last_run_ms=?2,next_run_ms=?3 WHERE responsibility_id=?1 AND version=?4",
                params![id,now,next,version]).map_err(storage)?;
        }
        tx.commit().map_err(storage)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::routines::RoutineDefinition;
    use cognitive_contracts::ops::{CaptureInboxRequest, ConfirmCommitmentRequest};
    const DAY:i64=1_780_272_000_000;

    fn def() -> RoutineDefinition {
        RoutineDefinition {
            title:"Overdue follow-ups".into(), objective:"Count overdue commitments".into(),
            scope:"personal".into(), owner:"owner".into(),
            trigger:Some(RoutineTrigger::Schedule{schedule:"1 0 * * *".into(),timezone:"Etc/UTC".into()}),
            allowed_sources:vec!["inbox".into()], approval_boundary:Some(BOUNDARY.into()),
            expected_output:Some(RECIPE.into()),budget:RoutineBudget::default(),
            success_condition:Some("Local receipt".into()),stop_condition:Some("Owner stops".into()),
            stale_data_policy:"fail".into(),missed_execution_policy:"catch_up".into(),requires_approval_for:vec![],
        }
    }
    fn grant()->ResponsibilityFollowupActivation{
        ResponsibilityFollowupActivation{expected_version:1,scope:"personal".into(),quiet_start_hour:0,quiet_end_hour:0}
    }
    fn overdue(store:&mut DurableStore,scope:&str){
        let inbox=store.capture_inbox_item(&CaptureInboxRequest{request_id:format!("capture-{scope}"),
            raw_text:"Synthetic overdue commitment".into(),source:"synthetic".into(),scope:scope.into(),
            url_ref:None,owner_timezone:"Etc/UTC".into()},DAY).unwrap();
        store.confirm_inbox_commitment(&ConfirmCommitmentRequest{confirm_request_id:format!("confirm-{scope}"),
            inbox_id:inbox.inbox_id,title:"Synthetic commitment".into(),due_local_date:None,due_at_ms:Some(DAY-1000),
            is_all_day:false,timezone:"Etc/UTC".into()},DAY).unwrap();
    }
    #[test]
    fn scoped_owner_grant_persists_and_delivers_once() {
        let temp=tempfile::tempdir_in(concat!(env!("CARGO_MANIFEST_DIR"),"/../..")).unwrap();
        let db=temp.path().join("followup.db");
        let (id,due);
        {
            let mut store=DurableStore::open(&db).unwrap();
            overdue(&mut store,"personal"); overdue(&mut store,"other");
            let legacy=store.create_responsibility(&def(),DAY).unwrap();
            assert!(!store.activate_responsibility(&legacy.responsibility_id,DAY).unwrap().execution_wired);
            id=store.create_responsibility(&def(),DAY).unwrap().responsibility_id;
            let mut bad=grant();bad.scope="other".into();
            assert!(store.activate_responsibility_followup(&id,&bad,DAY).is_err());
            let view=store.activate_responsibility_followup(&id,&grant(),DAY).unwrap();
            assert!(view.execution_wired);
            due=view.next_run_ms.unwrap();
            store.tick_responsibility_followups(due).unwrap();
            store.tick_responsibility_followups(due).unwrap();
        }
        let mut store=DurableStore::open(&db).unwrap();
        store.tick_responsibility_followups(due).unwrap();
        let rows:(i64,i64)=store.conn.query_row("SELECT count(*),max(overdue_count) FROM responsibility_followup_runs",
            [],|r|Ok((r.get(0)?,r.get(1)?))).unwrap();
        assert_eq!(rows,(1,1));
        let count:i64=store.conn.query_row("SELECT count(*) FROM notifications WHERE scope='personal' AND title='Overdue commitment follow-up'",
            [],|r|r.get(0)).unwrap();
        assert_eq!(count,1);
        assert!(store.get_responsibility(&id).unwrap().execution_wired);
        let next=store.get_responsibility(&id).unwrap().next_run_ms.unwrap();
        store.pause_responsibility(&id,due).unwrap();
        store.tick_responsibility_followups(next).unwrap();
        assert_eq!(store.conn.query_row("SELECT count(*) FROM responsibility_followup_runs",[],|r|r.get::<_,i64>(0)).unwrap(),1);
        let edited=store.edit_responsibility(&id,&def(),Some(1),next).unwrap();
        assert_eq!(edited.version,2);assert!(!edited.execution_wired);
        assert!(store.activate_responsibility_followup(&id,&grant(),next).is_err());
    }

    #[test]
    fn pause_quiet_hours_budget_and_terminal_states() {
        let temp=tempfile::tempdir_in(concat!(env!("CARGO_MANIFEST_DIR"),"/../..")).unwrap();
        let mut store=DurableStore::open(&temp.path().join("followup.db")).unwrap();
        overdue(&mut store,"personal");
        let mut d=def();
        d.trigger=Some(RoutineTrigger::Schedule{schedule:"* * * * *".into(),timezone:"Etc/UTC".into()});
        d.budget.max_runs_per_day=1;
        let id=store.create_responsibility(&d,DAY).unwrap().responsibility_id;
        let mut g=grant();g.quiet_end_hour=1;
        let due=store.activate_responsibility_followup(&id,&g,DAY).unwrap().next_run_ms.unwrap();
        store.tick_responsibility_followups(due).unwrap();
        let rows=|s:&DurableStore|s.conn.query_row("SELECT count(*) FROM responsibility_followup_runs",[],|r|r.get::<_,i64>(0)).unwrap();
        assert_eq!(rows(&store),0);
        let wake=DAY+3_600_000;
        store.set_global_pause(true,Some("hold"),wake).unwrap();
        store.tick_responsibility_followups(wake).unwrap();
        assert_eq!(rows(&store),0);
        store.set_global_pause(false,None,wake).unwrap();
        store.tick_responsibility_followups(wake).unwrap();
        assert_eq!(rows(&store),1);
        store.tick_responsibility_followups(wake+60_000).unwrap();
        assert_eq!(rows(&store),2);
        assert_eq!(store.conn.query_row("SELECT outcome FROM responsibility_followup_runs ORDER BY finished_ms DESC LIMIT 1",[],|r|r.get::<_,String>(0)).unwrap(),"budget_exhausted");
        store.complete_responsibility(&id,wake+60_000).unwrap();
        store.tick_responsibility_followups(wake+120_000).unwrap();
        assert_eq!(rows(&store),2);
        assert!(!store.get_responsibility(&id).unwrap().execution_wired);
        store.disable_responsibility(&id,wake+120_000).unwrap();
        assert!(store.resume_responsibility(&id,wake+120_000).is_err());
        assert_eq!(store.delete_responsibility(&id,wake+120_000).unwrap().runs_retained,2);
    }

    #[test]
    fn failed_receipt_rolls_back_delivery_and_competing_ticks_deduplicate() {
        let temp=tempfile::tempdir_in(concat!(env!("CARGO_MANIFEST_DIR"),"/../..")).unwrap();
        let db=temp.path().join("followup.db");
        let due;
        {
            let mut store=DurableStore::open(&db).unwrap();
            overdue(&mut store,"personal");
            let id=store.create_responsibility(&def(),DAY).unwrap().responsibility_id;
            due=store.activate_responsibility_followup(&id,&grant(),DAY).unwrap().next_run_ms.unwrap();
            store.conn.execute_batch("CREATE TRIGGER fail_receipt BEFORE INSERT ON responsibility_followup_runs BEGIN SELECT RAISE(ABORT,'injected'); END;").unwrap();
            assert!(store.tick_responsibility_followups(due).is_err());
            assert_eq!(store.conn.query_row("SELECT count(*) FROM notifications WHERE title='Overdue commitment follow-up'",[],|r|r.get::<_,i64>(0)).unwrap(),0);
            assert_eq!(store.get_responsibility(&id).unwrap().next_run_ms,Some(due));
            store.conn.execute_batch("DROP TRIGGER fail_receipt").unwrap();
        }
        let barrier=std::sync::Arc::new(std::sync::Barrier::new(2));
        std::thread::scope(|scope| {
            for _ in 0..2 {
                let barrier=barrier.clone();let db=&db;
                scope.spawn(move||{
                    let mut store=DurableStore::open(db).unwrap();
                    barrier.wait();
                    store.tick_responsibility_followups(due).unwrap();
                });
            }
        });
        let store=DurableStore::open(&db).unwrap();
        assert_eq!(store.conn.query_row("SELECT count(*) FROM responsibility_followup_runs",[],|r|r.get::<_,i64>(0)).unwrap(),1);
        assert_eq!(store.conn.query_row("SELECT count(*) FROM notifications WHERE title='Overdue commitment follow-up'",[],|r|r.get::<_,i64>(0)).unwrap(),1);
    }
}
