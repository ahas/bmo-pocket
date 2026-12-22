//! What the host asks of the services beside it: one HTTP request sent once, and the wait on it from a caller that
//! stands in no runtime.

use http::{Request, StatusCode, Uri};
use http_body_util::{BodyExt, Full};
use hyper::body::Bytes;
use hyper_util::rt::TokioIo;
use serde_json::Value;
use tokio::net::TcpStream;

pub(crate) struct Call<'a> {
  // What the service is called where a failure to reach it is said.
  pub service: &'a str,
  pub address: &'a str,
  pub method: &'a str,
  pub token: &'a str,
  pub headers: &'a [(&'a str, &'a str)],
  pub body: String,
}

// The call sent to `path`, made of the address as it reads, answering its status and the JSON it said, null where it
// said none. A request that cannot be built is said as `unbuilt`, else as the call on its path.
pub(crate) async fn exchange(
  call: Call<'_>,
  path: impl FnOnce(&Uri) -> String,
  unbuilt: Option<&str>,
) -> Result<(StatusCode, Value), String> {
  let Call {
    service,
    address,
    method,
    token,
    headers,
    body,
  } = call;
  let base: Uri = address
    .parse()
    .map_err(|why| format!("the {service} address `{address}` does not read: {why}"))?;
  let host = base
    .host()
    .ok_or_else(|| format!("the {service} address `{address}` names no host"))?
    .to_owned();
  let port = base.port_u16().unwrap_or(80);
  let path = path(&base);
  let stream = TcpStream::connect((host.as_str(), port))
    .await
    .map_err(|why| format!("the {service} at {address} is out of reach: {why}"))?;
  let (mut sender, connection) = hyper::client::conn::http1::handshake(TokioIo::new(stream))
    .await
    .map_err(|why| format!("the {service} at {address} could not be spoken to: {why}"))?;

  tokio::spawn(connection);

  let mut request = Request::builder()
    .method(method)
    .uri(&path)
    .header("host", format!("{host}:{port}"))
    .header("authorization", format!("Bearer {token}"))
    .header("content-type", "application/json");

  for (name, value) in headers {
    request = request.header(*name, *value);
  }

  let request = request.body(Full::new(Bytes::from(body))).map_err(|why| {
    let what = unbuilt.map_or_else(|| format!("the call on {path}"), str::to_owned);

    format!("{what} could not be built: {why}")
  })?;
  let answer = sender
    .send_request(request)
    .await
    .map_err(|why| format!("the {service} at {address} is out of reach: {why}"))?;
  let status = answer.status();
  let said = answer
    .into_body()
    .collect()
    .await
    .map_err(|why| format!("the {service} at {address} answered unreadably: {why}"))?
    .to_bytes();

  Ok((status, serde_json::from_slice(&said).unwrap_or(Value::Null)))
}

// `work` run to its end on a thread and runtime of its own, so a caller inside a runtime blocks none of its threads;
// `whose` names the thread where it fails.
pub(crate) fn blocking<T: Send + 'static>(
  whose: &str,
  work: impl std::future::Future<Output = T> + Send + 'static,
) -> Result<T, String> {
  std::thread::spawn(move || {
    tokio::runtime::Builder::new_current_thread()
      .enable_all()
      .build()
      .map_err(|why| why.to_string())
      .map(|runtime| runtime.block_on(work))
  })
  .join()
  .map_err(|_| format!("the {whose} thread failed"))?
}
