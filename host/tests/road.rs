//! The road a same-machine call to one of the host's faces takes (`docs/host.md`, 「The faces」): the
//! face's socket where one answers beside its port on this machine, its address everywhere else. The
//! control socket is not this road: the host binds that path itself, as it always did.

use axum::routing::get;
use axum::{Json, Router};

/// A stand-in face answering the road route on one road and naming that road by.
fn road(said: &'static str) -> Router {
  Router::new().route("/road", get(move || async move { Json(serde_json::json!({ "by": said })) }))
}

async fn answered_by(base: &str) -> String {
  let plain = bmo_app_transport::client(base).expect("a client for the address");
  let answered: serde_json::Value = plain
    .get(format!("{base}/road"))
    .send()
    .await
    .expect("the face answered")
    .json()
    .await
    .expect("the answer reads");
  answered["by"].as_str().expect("the answer named its road").to_owned()
}

#[tokio::test]
async fn a_call_to_a_face_with_a_socket_beside_its_port_is_answered_on_that_socket() {
  let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("a loopback port");
  let base = format!("http://{}", listener.local_addr().expect("the port is known"));
  // The road is answered by the listener, the path kept by its standing: the test serves on the
  // one and clears the other when its own assertions have run.
  let sockets = bmo_app_transport::beside(&listener);
  let (on_socket, standing) = sockets.into_iter().next().expect("the socket beside the port").into_parts();
  let over_address = tokio::spawn(async move { axum::serve(listener, road("address")).await });
  let over_socket = tokio::spawn(async move { axum::serve(on_socket, road("socket")).await });

  let said = answered_by(&base).await;

  assert_eq!(said, "socket", "the call reached the face by its socket");
  over_address.abort();
  over_socket.abort();
  drop(standing);
}

#[tokio::test]
async fn a_call_to_a_face_with_no_socket_beside_its_port_is_answered_on_its_address() {
  let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.expect("a loopback port");
  let base = format!("http://{}", listener.local_addr().expect("the port is known"));
  if let Some(standing) = bmo_app_transport::path_for(&base) {
    let _ = std::fs::remove_file(standing);
  }
  let over_address = tokio::spawn(async move { axum::serve(listener, road("address")).await });

  let said = answered_by(&base).await;

  assert_eq!(said, "address", "with no socket the address carries the call");
  over_address.abort();
}
