//! [Fixture: Loopback HTTP Wire Test] Native form lifecycle, not a simulated browser.
use cognitive_api::{build_authenticated_router, ApiServerState};
use cognitive_contracts::ops::InboxItem;
use cognitive_controller::ControllerService;
use cognitive_memory::DurableStore;
use cognitive_policy::PolicyConfig;
use reqwest::{header, redirect::Policy, Client, StatusCode};

#[tokio::test]
async fn browser_commitment_requires_a_date_and_completes_once_across_restart() {
    let temp = tempfile::tempdir().unwrap();
    let db = temp.path().join("today.db");
    let ctl = ControllerService::open(&db,
        PolicyConfig::strict_local_slice(temp.path().join("artifacts"), false)).unwrap();
    let token="synthetic-commitments-owner-012345";
    let app=build_authenticated_router(ApiServerState::new(ctl,token.into()));
    let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin=format!("http://{}",listener.local_addr().unwrap());
    let server=tokio::spawn(async move {axum::serve(listener,app).await.unwrap()});
    let client=Client::builder().no_proxy().redirect(Policy::none()).build().unwrap();
    let post=|path:&str| client.post(format!("{origin}{path}")).bearer_auth(token).header(header::ORIGIN,&origin);
    let read=|path:&str| client.get(format!("{origin}{path}")).bearer_auth(token);
    let zone="America/Los_Angeles";

    let capture="/dashboard/inbox/submit";
    let note=format!("{} on 2027-01-03","é".repeat(83));
    let capture_form=[("raw_text",note.as_str()),("tz",zone),("capture_id","42-44-1")];
    assert_eq!(client.post(format!("{origin}{capture}")).bearer_auth(token).form(&capture_form)
        .send().await.unwrap().status(),StatusCode::FORBIDDEN);
    assert_eq!(read(capture).send().await.unwrap().status(),StatusCode::METHOD_NOT_ALLOWED);
    for _ in 0..2 {
        let response=post(capture).form(&capture_form).send().await.unwrap();
        assert_eq!(response.status(),StatusCode::SEE_OTHER);
        assert_eq!(response.headers().get(header::CACHE_CONTROL).unwrap(),"no-store");
        let location=response.headers().get(header::LOCATION).unwrap().to_str().unwrap();
        let page=read(location).send().await.unwrap().text().await.unwrap();
        assert!(page.contains(r#"name="due_local_date" required"#));
        assert!(page.contains("All-day commitment"));
        assert!(page.contains("2027-01-03"));
    }
    let inbox=read("/v1/inbox").send().await.unwrap().json::<Vec<InboxItem>>().await.unwrap();
    assert_eq!(inbox.len(),1);
    let id=inbox[0].inbox_id.as_str();
    let confirm="/dashboard/inbox/confirm";
    let send_confirm=|date:&str| post(confirm).form(&[("inbox_id",id),("title","Call Rina"),("due_local_date",date),("tz",zone)]);
    assert_eq!(send_confirm("").send().await.unwrap().status(),StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(send_confirm("2027-02-30").send().await.unwrap().status(),StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(read("/v1/inbox").send().await.unwrap().json::<Vec<InboxItem>>().await.unwrap()[0].linked_commitment_id,None);
    for _ in 0..2 {
        let response=send_confirm("2026-12-31").send().await.unwrap();
        assert_eq!(response.status(),StatusCode::SEE_OTHER);
    }
    assert_eq!(send_confirm("2027-01-02").send().await.unwrap().status(),StatusCode::CONFLICT);
    let target=read("/v1/inbox").send().await.unwrap().json::<Vec<InboxItem>>().await.unwrap()[0].linked_commitment_id.clone().unwrap();
    // 2027-01-01T02:00Z is still 2026-12-31 in Los Angeles.
    let today=read("/dashboard?tz=America/Los_Angeles&now_ms=1798768800000").send().await.unwrap().text().await.unwrap();
    assert!(today.contains("Today (2026-12-31)"));
    assert!(today.contains("Call Rina"));
    assert!(today.contains(r#"aria-label="Complete: Call Rina""#));
    assert!(today.contains(r#"name="expected_version" value="1""#));

    let complete="/dashboard/commitments/complete";
    let send_complete=|version:&str| post(complete).form(&[("commitment_id",target.as_str()),("expected_version",version),("tz",zone)]);
    assert_eq!(send_complete("2").send().await.unwrap().status(),StatusCode::CONFLICT);
    let store=DurableStore::open(&db).unwrap();
    let pending=store.get_commitment(&target).unwrap();
    assert_eq!(pending.status,"upcoming");
    assert_eq!(pending.due_local_date.as_deref(),Some("2026-12-31"));
    assert_eq!(pending.timezone,zone);
    assert!(pending.is_all_day);
    assert_eq!(send_complete("1").send().await.unwrap().status(),StatusCode::SEE_OTHER);
    let completed=store.get_commitment(&target).unwrap();
    assert_eq!(completed.outcome_note.as_deref(),Some("Completed from Today"));
    assert_eq!(completed.version,2);
    assert_eq!(send_complete("1").send().await.unwrap().status(),StatusCode::SEE_OTHER);
    let page=read("/dashboard").send().await.unwrap().text().await.unwrap();
    assert!(!page.contains(r#"aria-label="Complete: Call Rina""#));
    assert!(page.contains("Commitment completed"));
    server.abort();
    drop(store);
    let reopened=DurableStore::open(&db).unwrap();
    assert_eq!(reopened.get_commitment(&target).unwrap(),completed);
    assert_eq!(reopened.get_inbox_item(id).unwrap().linked_commitment_status.as_deref(),Some("completed"));
}

#[test]
fn concurrent_confirmation_through_separate_connections_retains_one_row() {
    use cognitive_contracts::ops::{CaptureInboxRequest,ConfirmCommitmentRequest};
    use std::sync::{Arc,Barrier};
    let temp=tempfile::tempdir().unwrap();
    let db=temp.path().join("race.db");
    let mut store=DurableStore::open(&db).unwrap();
    let item=store.capture_inbox_item(&CaptureInboxRequest{
        request_id:"race-capture".into(),raw_text:"Read an article".into(),source:"test".into(),
        scope:"inbox.personal".into(),url_ref:None,owner_timezone:"UTC".into(),
    },1).unwrap();
    let lock=Arc::new(Barrier::new(2));
    let run=|key:&str| {
        let (db,id,lock,key)=(db.clone(),item.inbox_id.clone(),lock.clone(),key.to_owned());
        std::thread::spawn(move || {
            let mut store=DurableStore::open(&db).unwrap();
            lock.wait();
            store.confirm_inbox_commitment(&ConfirmCommitmentRequest {
                confirm_request_id:key,inbox_id:id,title:"Read an article".into(),
                due_local_date:Some("2028-02-29".into()),due_at_ms:None,is_all_day:true,timezone:"UTC".into(),
            },2).unwrap()
        })
    };
    let first=run("first");
    let second=run("second");
    assert_eq!(first.join().unwrap(),second.join().unwrap());
    assert_eq!(store.build_today_view("UTC",3).unwrap().scheduled_items.len(),1);
}
