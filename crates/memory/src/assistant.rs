//! Durable, non-tool conversational turns. Only this store can associate an inferred reply.
use cognitive_contracts::ContractError;
use rusqlite::{params, OptionalExtension, TransactionBehavior};

use crate::{world::storage, DurableStore};

pub const MAX_ASSISTANT_PROMPT_BYTES: usize = 2000;
pub const MAX_ASSISTANT_REPLY_BYTES: usize = 4000;
pub const ASSISTANT_LEASE_MS: i64 = 75_000;
const MAX_CONTEXT_BYTES: usize = 4800;

#[derive(Debug)]
pub struct AssistantThread {
    pub id: String,
    pub title: String,
}

#[derive(Debug)]
pub struct AssistantTurn {
    pub prompt: String,
    pub reply: Option<String>,
    pub model: Option<String>,
    pub state: String,
}

#[derive(Debug)]
pub struct AssistantView {
    pub thread_id: Option<String>,
    pub threads: Vec<AssistantThread>,
    pub turns: Vec<AssistantTurn>,
    pub request_id: String,
    pub paused: bool,
}

#[derive(Debug)]
pub struct AssistantClaim {
    pub turn_id: String,
    pub generation: i64,
    pub messages: Vec<AssistantMessage>,
}

#[derive(Debug)]
pub struct AssistantMessage {
    pub role: &'static str,
    pub content: String,
}

fn valid_key(key: &str) -> bool {
    key.len() == 32 && key.bytes().all(|x| x.is_ascii_hexdigit() && !x.is_ascii_uppercase())
}

fn paused(db: &rusqlite::Connection) -> Result<bool, ContractError> {
    db.query_row("SELECT global_pause FROM system_control WHERE singleton_id=1", [], |row| row.get(0))
        .map_err(storage)
}

impl DurableStore {
    pub fn assistant_view(&self, selected: Option<&str>) -> Result<AssistantView, ContractError> {
        let mut stmt = self.conn.prepare(
            "SELECT t.thread_id,t.title FROM assistant_conversations a
             JOIN conversation_threads t USING(thread_id) WHERE t.scope='personal' AND t.archived=0
             ORDER BY t.updated_at_ms DESC,t.thread_id ASC LIMIT 40",
        ).map_err(storage)?;
        let threads = stmt.query_map([], |r| Ok(AssistantThread { id:r.get(0)?, title:r.get(1)? }))
            .map_err(storage)?.collect::<Result<Vec<_>,_>>().map_err(storage)?;
        let thread_id = selected.map(ToOwned::to_owned);
        let mut turns = Vec::new();
        if let Some(ref id) = thread_id {
            if !self.conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM assistant_conversations a JOIN conversation_threads t USING(thread_id)
                  WHERE t.scope='personal' AND t.archived=0 AND t.thread_id=?1)", [id], |r| r.get::<_,bool>(0)
            ).map_err(storage)? {
                return Err(ContractError::NotFound("assistant conversation".into()));
            }
            let mut stmt = self.conn.prepare(
                "SELECT u.content,r.content,r.model_id,a.state FROM assistant_turns a
                 JOIN conversation_messages u ON u.message_id=a.owner_message_id
                 LEFT JOIN conversation_messages r ON r.message_id=a.reply_message_id
                 WHERE a.thread_id=?1 ORDER BY a.created_at_ms DESC,a.rowid DESC LIMIT 30",
            ).map_err(storage)?;
            turns = stmt.query_map([id], |r| Ok(AssistantTurn{
                prompt:r.get(0)?,reply:r.get(1)?,model:r.get(2)?,state:r.get(3)?,
            })).map_err(storage)?.collect::<Result<Vec<_>,_>>().map_err(storage)?;
            turns.reverse();
        }
        Ok(AssistantView {
            thread_id, threads, turns, paused:paused(&self.conn)?,
            request_id:self.conn.query_row("SELECT lower(hex(randomblob(16)))",[],|r|r.get(0)).map_err(storage)?,
        })
    }

    pub fn queue_assistant_turn(&mut self, thread: Option<&str>, key: &str, raw: &str, now: i64)
        -> Result<String, ContractError> {
        self.ensure_storage_writable()?;
        let prompt = raw.trim();
        if !valid_key(key) || prompt.is_empty() || prompt.len()>MAX_ASSISTANT_PROMPT_BYTES {
            return Err(ContractError::InvalidState("invalid assistant submission".into()));
        }
        let new_id = format!("chat-{key}");
        let id = thread.unwrap_or(&new_id);
        let turn = format!("turn-{key}");
        let msg = format!("owner-{key}");
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(storage)?;
        let prior: Option<(String,String)> = tx.query_row(
            "SELECT a.thread_id,m.content FROM assistant_turns a
             JOIN conversation_messages m ON m.message_id=a.owner_message_id WHERE a.turn_id=?1",
            [&turn], |r| Ok((r.get(0)?,r.get(1)?)),
        ).optional().map_err(storage)?;
        if let Some((old_id, old_prompt)) = prior {
            return if id==old_id && prompt==old_prompt {
                Ok(old_id)
            } else {
                Err(ContractError::InvalidState("assistant request already used".into()))
            };
        }
        if paused(&tx)? {
            return Err(ContractError::GlobalPauseActive {reason:"assistant paused".into()});
        }
        if thread.is_none() {
            let title: String=prompt.chars().take(48).collect();
            tx.execute(
                "INSERT INTO conversation_threads
                 (thread_id,scope,title,model_id,archived,created_at_ms,updated_at_ms)
                 VALUES(?1,'personal',?2,'',0,?3,?3)", params![id,title,now],
            ).map_err(storage)?;
            tx.execute("INSERT INTO assistant_conversations(thread_id) VALUES(?1)",[id]).map_err(storage)?;
        } else if !tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM assistant_conversations a JOIN conversation_threads t USING(thread_id)
             WHERE t.thread_id=?1 AND t.scope='personal' AND t.archived=0)", [id], |r| r.get::<_,bool>(0)
        ).map_err(storage)? {
            return Err(ContractError::NotFound("assistant conversation".into()));
        }
        if tx.query_row(
            "SELECT EXISTS(SELECT 1 FROM assistant_turns WHERE thread_id=?1 AND state IN ('queued','running'))",
            [id], |r| r.get::<_,bool>(0),
        ).map_err(storage)? {
            return Err(ContractError::InvalidState("assistant conversation has a pending reply".into()));
        }
        tx.execute(
            "INSERT INTO conversation_messages(message_id,thread_id,role,content,created_at_ms)
             VALUES(?1,?2,'owner',?3,?4)",params![msg,id,prompt,now],
        ).map_err(storage)?;
        tx.execute(
            "INSERT INTO assistant_turns(turn_id,thread_id,owner_message_id,state,created_at_ms)
             VALUES(?1,?2,?3,'queued',?4)",params![turn,id,msg,now],
        ).map_err(storage)?;
        tx.execute("UPDATE conversation_threads SET updated_at_ms=?2 WHERE thread_id=?1",params![id,now])
            .map_err(storage)?;
        tx.commit().map_err(storage)?;
        Ok(id.into())
    }

    pub fn claim_assistant_turn(&mut self, now: i64) -> Result<Option<AssistantClaim>, ContractError> {
        self.ensure_storage_writable()?;
        let tx = self.conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(storage)?;
        if paused(&tx)? { return Ok(None); }
        let job: Option<(String,String,i64,i64,String)> = tx.query_row(
            "SELECT a.turn_id,a.thread_id,a.generation,a.rowid,m.content
             FROM assistant_turns a JOIN conversation_threads t USING(thread_id)
             JOIN conversation_messages m ON m.message_id=a.owner_message_id
             WHERE t.archived=0 AND t.scope='personal'
             AND (a.state='queued' OR (a.state='running' AND a.lease_until_ms<=?1))
             ORDER BY a.created_at_ms,a.rowid LIMIT 1",
            [now], |r| Ok((r.get(0)?,r.get(1)?,r.get(2)?,r.get(3)?,r.get(4)?)),
        ).optional().map_err(storage)?;
        let Some((turn_id,thread_id,generation,rowid,prompt))=job else { return Ok(None); };
        // An abandoned request can be attempted once again. A second expired lease is terminal.
        if generation>=2 {
            tx.execute("UPDATE assistant_turns SET state='unavailable',lease_until_ms=0 WHERE turn_id=?1",[turn_id])
                .map_err(storage)?;
            tx.commit().map_err(storage)?;
            return Ok(None);
        }
        let mut bytes = prompt.len();
        let mut messages = Vec::new();
        {
            // Only complete pairs written by this module may influence the next answer.
            let mut stmt=tx.prepare(
                "SELECT u.content,r.content FROM assistant_turns a
                 JOIN conversation_messages u ON u.message_id=a.owner_message_id
                 JOIN conversation_messages r ON r.message_id=a.reply_message_id
                 WHERE a.thread_id=?1 AND a.rowid<?2 AND a.state='complete'
                 ORDER BY a.rowid DESC LIMIT 4",
            ).map_err(storage)?;
            let rows=stmt.query_map(params![thread_id,rowid],|r| Ok((r.get::<_,String>(0)?,r.get::<_,String>(1)?)))
                .map_err(storage)?;
            for row in rows {
                let (owner,reply)=row.map_err(storage)?;
                bytes+=owner.len()+reply.len();
                if bytes>MAX_CONTEXT_BYTES { break; }
                messages.push(AssistantMessage{role:"assistant",content:reply});
                messages.push(AssistantMessage{role:"user",content:owner});
            }
        }
        messages.reverse();
        messages.push(AssistantMessage{role:"user",content:prompt});
        let generation=generation+1;
        tx.execute("UPDATE assistant_turns SET state='running',generation=?2,lease_until_ms=?3 WHERE turn_id=?1",
            params![turn_id,generation,now.saturating_add(ASSISTANT_LEASE_MS)]).map_err(storage)?;
        tx.commit().map_err(storage)?;
        Ok(Some(AssistantClaim{turn_id,generation,messages}))
    }

    pub fn finish_assistant_turn(&mut self, claim: &AssistantClaim, output: Option<(&str,&str)>, now: i64)
        -> Result<bool, ContractError> {
        self.ensure_storage_writable()?;
        let tx=self.conn.transaction_with_behavior(TransactionBehavior::Immediate).map_err(storage)?;
        let thread: Option<String>=tx.query_row(
            "SELECT a.thread_id FROM assistant_turns a JOIN conversation_threads t USING(thread_id)
             WHERE a.turn_id=?1 AND a.generation=?2 AND a.state='running' AND a.lease_until_ms>?3
             AND t.scope='personal' AND t.archived=0",
            params![claim.turn_id,claim.generation,now], |r|r.get(0),
        ).optional().map_err(storage)?;
        let Some(thread)=thread else { return Ok(false); };
        if paused(&tx)? {
            tx.execute(
                "UPDATE assistant_turns SET state='unavailable',lease_until_ms=0 WHERE turn_id=?1",
                [&claim.turn_id],
            ).map_err(storage)?;
        } else if let Some((reply,model))=output.filter(|(r,m)| !r.trim().is_empty()
            && r.len()<=MAX_ASSISTANT_REPLY_BYTES && !m.is_empty() && m.len()<=160) {
            let msg=format!("reply-{}",claim.turn_id);
            tx.execute(
                "INSERT INTO conversation_messages(message_id,thread_id,role,content,model_id,created_at_ms)
                 VALUES(?1,?2,'assistant',?3,?4,?5)",params![msg,thread,reply,model,now],
            ).map_err(storage)?;
            tx.execute("UPDATE assistant_turns SET state='complete',reply_message_id=?2,lease_until_ms=0
                        WHERE turn_id=?1",params![claim.turn_id,msg]).map_err(storage)?;
            tx.execute("UPDATE conversation_threads SET updated_at_ms=?2 WHERE thread_id=?1",params![thread,now])
                .map_err(storage)?;
        } else {
            tx.execute("UPDATE assistant_turns SET state='unavailable',lease_until_ms=0 WHERE turn_id=?1",
                [&claim.turn_id]).map_err(storage)?;
        }
        tx.commit().map_err(storage)?;
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn upgrade_reopen_recover_and_keep_one_reply_with_scoped_history() {
        let dir=tempfile::tempdir().unwrap();
        let db=dir.path().join("assistant.db");
        let mut old=DurableStore::open_up_to_version(&db,16).unwrap();
        old.create_thread("private","career.private","Private","",1).unwrap();
        old.append_thread_message("private","owner","private information",None,2).unwrap();
        drop(old);
        let mut store=DurableStore::open(&db).unwrap();
        assert_eq!(store.current_schema_version().unwrap(),17);
        assert!(store.assistant_view(Some("private")).is_err());
        let first="00000000000000000000000000000001";
        let id=store.queue_assistant_turn(None,first,"Remember violet",10).unwrap();
        assert_eq!(store.queue_assistant_turn(None,first,"Remember violet",11).unwrap(),id);
        assert!(store.queue_assistant_turn(None,first,"different content",11).is_err());
        let second="00000000000000000000000000000002";
        assert!(store.queue_assistant_turn(Some(&id),second,"Repeat it",11).is_err());
        let claim=store.claim_assistant_turn(13).unwrap().unwrap();
        assert_eq!(claim.messages.iter().map(|m|m.content.as_str()).collect::<Vec<_>>(),["Remember violet"]);
        drop(store);
        let mut store=DurableStore::open(&db).unwrap();
        assert_eq!(store.assistant_view(Some(&id)).unwrap().turns[0].state,"running");
        assert!(store.claim_assistant_turn(14).unwrap().is_none());
        let resumed=store.claim_assistant_turn(13+ASSISTANT_LEASE_MS).unwrap().unwrap();
        let now=14+ASSISTANT_LEASE_MS;
        assert!(!store.finish_assistant_turn(&claim,Some(("stale","test-model")),now).unwrap());
        assert!(store.finish_assistant_turn(&resumed,Some(("Violet.","test-model")),now).unwrap());
        assert!(!store.finish_assistant_turn(&resumed,Some(("duplicate","test-model")),now+1).unwrap());
        // A legacy writer must not be able to provide model context or fake Assistant provenance.
        store.append_thread_message(&id,"assistant","legacy untrusted",Some("claimed"),now+2).unwrap();
        store.queue_assistant_turn(Some(&id),second,"Repeat it",now+3).unwrap();
        let next=store.claim_assistant_turn(now+4).unwrap().unwrap();
        assert_eq!(next.messages.iter().map(|m|(m.role,m.content.as_str())).collect::<Vec<_>>(),
            [("user","Remember violet"),("assistant","Violet."),("user","Repeat it")]);
        store.set_global_pause(true,Some("test"),now+5).unwrap();
        assert!(store.finish_assistant_turn(&next,Some(("discard","test-model")),now+6).unwrap());
        let view=store.assistant_view(Some(&id)).unwrap();
        assert_eq!(view.turns.len(),2);
        assert_eq!(view.turns[0].reply.as_deref(),Some("Violet."));
        assert_eq!(view.turns[1].state,"unavailable");
        assert_eq!(view.turns[1].reply,None);
        assert!(store.claim_assistant_turn(now+7).unwrap().is_none());
    }
}
