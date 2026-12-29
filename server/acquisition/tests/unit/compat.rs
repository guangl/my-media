//! Loopback-only harness for legacy wire and state fixtures. Never linked by MyMedia.
use crate::{Acquisition, Result, config, preview, var};
use axum::{
    Router,
    extract::Request,
    http::{HeaderValue, header},
    middleware::{self, Next},
    response::Response as HttpResponse,
};
use connectrpc::{ConnectError, Limits, RequestContext, Response, ServiceRequest, ServiceResult};
use mymedia::subscriptions::v1::{ExecuteRequest, ExecuteResponse, SubscriptionsService};
use serde_json::Value;
use std::{
    env,
    ffi::OsString,
    sync::{Arc, atomic::Ordering},
    thread,
    time::Duration,
};
use subtle::ConstantTimeEq;
use tokio::{net::TcpListener, signal, task::spawn_blocking};

connectrpc::include_generated!();

pub(crate) struct Gateway(pub(crate) Arc<Acquisition>);
impl Gateway {
    pub(crate) async fn dispatch(
        &self,
        action: String,
        parameters: &str,
    ) -> std::result::Result<Value, ConnectError> {
        let Ok(body @ Value::Object(_)) = serde_json::from_str(parameters) else {
            return Err(ConnectError::invalid_argument("订阅参数必须为对象"));
        };
        let service = self.0.clone();
        spawn_blocking(move || service.command(&action, &body))
            .await
            .map_err(|_| ConnectError::internal("订阅操作失败"))?
            .map_err(ConnectError::invalid_argument)
    }
}

#[allow(refining_impl_trait)]
impl SubscriptionsService for Gateway {
    async fn execute(
        &self,
        ctx: RequestContext,
        r: ServiceRequest<'_, ExecuteRequest>,
    ) -> ServiceResult<ExecuteResponse> {
        let auth = ctx
            .header("authorization")
            .map(|h| h.as_bytes())
            .unwrap_or_default();
        if self.0.token.chars().count() < 16
            || !bool::from(auth.ct_eq(format!("Bearer {}", self.0.token).as_bytes()))
        {
            return Err(ConnectError::unauthenticated("请输入至少 16 位的服务令牌"));
        }
        let query = r.to_owned_message();
        let result = self.dispatch(query.action, &query.parameters_json).await?;
        Response::ok(ExecuteResponse {
            result_json: result.to_string(),
            ..Default::default()
        })
    }
}

async fn prevent_cache(req: Request, next: Next) -> HttpResponse {
    let mut reply = next.run(req).await;
    reply
        .headers_mut()
        .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    reply
}

fn router(service: Arc<Acquisition>) -> Router {
    let limit = 16 * 1024 * 1024;
    let rpc = connectrpc::Router::new()
        .add_service(Arc::new(Gateway(service)))
        .with_route_limits(
            "/mymedia.subscriptions.v1.SubscriptionsService/Execute",
            Limits::default()
                .with_max_request_body_size(limit)
                .with_max_message_size(limit),
        )
        .into_axum_service();
    Router::new()
        .route_service(
            "/mymedia.subscriptions.v1.SubscriptionsService/{method}",
            rpc,
        )
        .layer(middleware::from_fn(prevent_cache))
}

pub type Startup = std::result::Result<(), Box<dyn std::error::Error>>;

pub fn main() -> Startup {
    start(&env::args_os().skip(1).collect::<Vec<_>>())
}

pub(crate) fn start(args: &[OsString]) -> Startup {
    if let [command, rest @ ..] = args
        && command == "preview"
    {
        return preview::build(rest, &mut std::io::stdin().lock());
    }
    serve()
}

pub(crate) fn worker_enabled(preview: bool) -> bool {
    !preview && (!var("QB_URL").is_empty() || var("XUNLEI_PRIMARY") == "1")
}
pub(crate) fn report_cycle(outcome: Result<()>) {
    if let Err(e) = outcome {
        eprintln!("订阅检查失败 · {e}")
    }
}

#[tokio::main]
async fn serve() -> Startup {
    let path = config("STATE").unwrap_or("data/state.json".into());
    let preview = var("PREVIEW") == "1";
    let (service, rx) =
        Acquisition::open(std::path::absolute(path)?, var("TOKEN"), preview, false)?;
    let probe = service.clone();
    spawn_blocking(move || probe.refresh_downloader()).await?;
    let listener =
        TcpListener::bind(config("MYMEDIA_BIND").unwrap_or("127.0.0.1:8879".into())).await?;
    eprintln!("订阅服务正在监听 {}", listener.local_addr()?);
    let mut terminate = signal::unix::signal(signal::unix::SignalKind::terminate())?;
    let worker = service.clone();
    let shutdown = service.clone();
    let handle = thread::spawn(move || {
        if !worker_enabled(preview) {
            return;
        }
        while !worker.stopping() {
            report_cycle(worker.cycle());
            let _ = rx.recv_timeout(Duration::from_secs(10));
        }
    });
    axum::serve(listener, router(service))
        .with_graceful_shutdown(async move {
            tokio::select! {_=signal::ctrl_c()=>{},_=terminate.recv()=>{}}
            shutdown.stopping.store(true, Ordering::Relaxed);
            let _ = shutdown.wake.try_send(());
        })
        .await?;
    handle.join().map_err(|_| "调度线程异常")?;
    Ok(())
}
