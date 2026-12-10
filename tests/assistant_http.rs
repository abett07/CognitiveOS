//! [Fixture: Loopback HTTP Wire Test] Browser-shaped requests, with no fake model claim.
use cognitive_api::{build_authenticated_router, ApiServerState};
use cognitive_controller::ControllerService;
use cognitive_policy::PolicyConfig;
use reqwest::{header, redirect::Policy, Client, StatusCode};

#[tokio::test]
async fn assistant_form_is_private_idempotent_and_native() {
    let temp = tempfile::tempdir().unwrap();
    let ctl = ControllerService::open(&temp.path().join("assistant.db"),
        PolicyConfig::strict_local_slice(temp.path().join("artifacts"), false)).unwrap();
    let token="synthetic-assistant-wire-owner-token-01234";
    let state=ApiServerState::new(ctl,token.into()).with_assistant_enabled(true);
    let app=build_authenticated_router(state.clone());
    let listener=tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let origin=format!("http://{}",listener.local_addr().unwrap());
    let url=format!("{origin}/dashboard/assistant");
    let server=tokio::spawn(async move {axum::serve(listener,app).await.unwrap()});
    let client=Client::builder().no_proxy().redirect(Policy::none()).build().unwrap();
    assert_eq!(client.get(&url).send().await.unwrap().status(),StatusCode::UNAUTHORIZED);
    let request="00000000000000000000000000000a9f";
    let prompt="<b>this must stay literal</b>";
    let form=[("request",request),("prompt",prompt)];
    assert_eq!(client.post(&url).bearer_auth(token).form(&form).send().await.unwrap().status(),StatusCode::FORBIDDEN);
    let page=client.get(&url).bearer_auth(token).send().await.unwrap();
    assert_eq!(page.headers().get(header::CACHE_CONTROL).unwrap(),"no-store");
    assert!(page.headers().get("content-security-policy").unwrap().to_str().unwrap().contains("default-src 'none'"));
    assert!(!page.text().await.unwrap().contains("<script"));
    let post=client.post(&url).bearer_auth(token).header(header::ORIGIN,&origin).form(&form)
        .send().await.unwrap();
    assert_eq!(post.status(),StatusCode::SEE_OTHER);
    let target=post.headers().get(header::LOCATION).unwrap().to_str().unwrap().to_owned();
    let repeated=client.post(&url).bearer_auth(token).header(header::ORIGIN,&origin).form(&form).send().await.unwrap();
    assert_eq!(repeated.headers().get(header::LOCATION).unwrap(),target.as_str());
    let body=client.get(format!("{origin}{target}")).bearer_auth(token).send().await.unwrap().text().await.unwrap();
    assert_eq!(body.matches("this must stay literal").count(),2); // title and one turn
    assert!(body.contains("&lt;b&gt;this must stay literal&lt;/b&gt;"));
    assert!(!body.contains("<b>this must stay literal</b>"));
    assert!(body.contains("Refresh reply status"));
    assert!(!body.contains("Generated with"));
    server.abort();
}
