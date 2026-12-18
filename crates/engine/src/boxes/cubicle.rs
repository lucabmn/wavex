use super::*;
use reqwest::{Client, Method, RequestBuilder};
use tokio::time::sleep;

const BAD: &str = "Cubicle sent an unexpected reply.";
const OFFLINE: &str = "Wavex couldn't reach Cubicle.";
const PERMISSION: &str = "This Cubicle key lacks permission. Enter a key with write access.";
const TOKEN: &str = "Enter a Cubicle API key with write access.";
const FOREIGN: &str = "This Box doesn't have the expected Wavex label.";

pub(crate) struct Cubicle {
    path: PathBuf,
    base: String,
    client: Client,
    reason: Mutex<Option<String>>,
}

fn error(value: &Value) -> String {
    let code = value["error"]["code"].as_str().unwrap_or_default();
    let reason = value["error"]["reason"].as_str().unwrap_or_default();
    match (code,reason) {
        ("unauthenticated" | "connection_expired" | "connection_revoked", _) => TOKEN,
        ("insufficient_scope" | "insufficient_permission" | "forbidden", _) => PERMISSION,
        ("billing_required", _) => "Add payment details or compute credit to your Cubicle organization.",
        ("plan_required", _) => "Your Cubicle plan doesn't include this feature.",
        ("quota_exceeded", _) => "Your Cubicle organization has reached its quota.",
        ("box_create_disabled", _) => "Your Cubicle organization has disabled Box creation.",
        ("capacity", _) => "Cubicle has no spare capacity. Try again later.",
        ("unavailable", _) => "This feature isn't available on this Cubicle deployment.",
        ("rate_limited",_) => "Cubicle is limiting requests. Try again later.",
        ("blocked",_) => "Cubicle has blocked this request.",
        ("conflict","box_busy") => "Cubicle is busy changing this Box. Try again shortly.",
        ("conflict","box_no_memory") => "Cubicle couldn't restore the Box memory.",
        ("conflict","box_not_running") => "Start this Box before using it.",
        ("conflict","idempotency_conflict") => "The earlier Cubicle request had different settings.",
        ("conflict","name_taken"|"already_exists") => "This Box already exists in Cubicle.",
        ("not_found",_) => "Cubicle couldn't find this Box.",
        _ => "Cubicle couldn't complete the request.",
    }.into()
}

async fn send(request: RequestBuilder) -> Result<Value, String> {
    for attempt in 0..4 {
        let response = request.try_clone().ok_or(OFFLINE)?.send().await.map_err(|_| OFFLINE)?;
        let status = response.status();
        if status.as_u16() == 429 && attempt < 3 {
            let seconds = response.headers().get("Retry-After").and_then(|v| v.to_str().ok())
                .and_then(|s| s.parse().ok()).unwrap_or(1);
            if seconds > 300 { return Err("Cubicle is limiting requests. Try again later.".into()); }
            sleep(Duration::from_secs(seconds)).await;
            continue;
        }
        if status.as_u16() == 204 { return Ok(Value::Null); }
        let value = response.json::<Value>().await.map_err(|_| BAD)?;
        if status.is_success() { return Ok(value); }
        if value["error"]["code"] == "capacity" && attempt < 3 {
            sleep(Duration::from_secs(1 << attempt)).await;
            continue;
        }
        return Err(error(&value));
    }
    Err(OFFLINE.into())
}

fn owned(value: &Value, id: &str) -> Result<String, String> {
    if value["labels"]["wavex"] != id { return Err(FOREIGN.into()); }
    let uuid = value["id"].as_str().ok_or(BAD)?;
    uuid::Uuid::parse_str(uuid).map_err(|_| BAD)?;
    Ok(format!("/boxes/{uuid}"))
}

impl Cubicle {
    pub fn new(path: PathBuf) -> Self {
        Self { path, reason: Mutex::default(), base: "https://api.cubicle.sh/v1".into(),
            client: Client::builder().timeout(Duration::from_secs(100)).redirect(reqwest::redirect::Policy::none())
                .build().expect("Cubicle HTTP client") }
    }

    pub fn state(&self) -> CubicleState {
        let reason = self.reason.lock().unwrap().clone();
        CubicleState { connected: self.path.is_file() && reason.is_none(), reason, label: None }
    }

    async fn call(&self, request: RequestBuilder) -> Result<Value, String> {
        let reply = send(request).await;
        if let Err(message) = &reply && matches!(message.as_str(), TOKEN | PERMISSION) {
            *self.reason.lock().unwrap() = Some(message.clone());
        }
        reply
    }

    pub async fn save(&self, token: &str) -> Result<(), String> {
        if !token.starts_with("cbk_") || token.len() <= 4 || token.chars().any(char::is_whitespace) {
            return Err(TOKEN.into());
        }
        let me = send(self.client.get(format!("{}/me",self.base)).bearer_auth(token)).await?;
        if me["apiKey"]["scope"] != "write" { return Err(TOKEN.into()); }
        private(&self.path, token.as_bytes())?;
        *self.reason.lock().unwrap() = None;
        Ok(())
    }

    pub fn forget(&self) -> Result<(), String> {
        *self.reason.lock().unwrap() = None;
        if self.path.exists() { std::fs::remove_file(&self.path).map_err(|_| SAVE)?; }
        Ok(())
    }

    fn request(&self, method: Method, path: &str) -> Result<RequestBuilder, String> {
        let token = std::fs::read_to_string(&self.path).map_err(|_| TOKEN)?;
        Ok(self.client.request(method,format!("{}{path}",self.base)).bearer_auth(token))
    }

    async fn post(&self, path: &str, body: Value) -> Result<Value, String> {
        self.call(self.request(Method::POST,path)?.header("Idempotency-Key",uuid::Uuid::new_v4().to_string()).json(&body)).await
    }

    async fn find(&self, id: &str) -> Result<Option<Value>, String> {
        let page = self.call(self.request(Method::GET,"/boxes")?.query(&[("label",format!("wavex:{id}"))])).await?;
        let items = page["items"].as_array().ok_or(BAD)?;
        if items.len() > 1 || !page["next"].is_null() { return Err("Several Cubicle Boxes share this label.".into()); }
        if let Some(item) = items.first() { owned(item,id)?; }
        Ok(items.first().cloned())
    }

    async fn path(&self, id: &str) -> Result<String, String> {
        owned(&self.find(id).await?.ok_or("The Cubicle Box is missing.")?,id)
    }

    async fn settle(&self, id: &str, mut item: Value, wanted: &str) -> Result<String, String> {
        for _ in 0..60 {
            let path = owned(&item,id)?;
            if item["state"] == wanted { return Ok(path); }
            if item["state"] == "failed" { break; }
            sleep(Duration::from_secs(2)).await;
            item = self.call(self.request(Method::GET,&path)?).await?;
        }
        Err("Cubicle couldn't finish changing the Box.".into())
    }

    pub async fn running(&self, id: &str) -> Result<bool, String> {
        Ok(self.find(id).await?.is_some_and(|item| item["state"] == "running"))
    }

    pub async fn halt(&self, id: &str, delete: bool) -> Result<(), String> {
        let Some(item) = self.find(id).await? else { return Ok(()) };
        let path = owned(&item,id)?;
        if delete {
            let result = self.call(self.request(Method::DELETE,&path)?.query(&[("wait","true")])).await?;
            if !result.is_null() && self.find(id).await?.is_some() { return Err("Cubicle is still deleting the Box.".into()); }
        } else if item["state"] != "paused" {
            let reply = self.post(&format!("{path}/pause"),json!({"wait":true,"includeMemory":true})).await?;
            self.settle(id,reply,"paused").await?;
        }
        Ok(())
    }

    async fn upload(&self, path: &str, file: &str, data: &[u8]) -> Result<(), String> {
        self.call(self.request(Method::PUT,&format!("{path}/files"))?.query(&[("path",file)])
            .header("Content-Type","application/octet-stream").body(data.to_vec())).await?;
        Ok(())
    }

    async fn command(&self, path: &str, argv: &[&str]) -> Result<(), String> {
        if self.exit_code(path, argv).await? == 0 { return Ok(()); }
        Err("A setup command failed in the Cubicle Box.".into())
    }

    async fn exit_code(&self, path: &str, argv: &[&str]) -> Result<u64, String> {
        let url = format!("{path}/commands");
        let mut result = self.post(&url,json!({"argv":argv,"timeoutSeconds":600})).await?;
        let command = result["id"].as_str().ok_or(BAD)?.to_owned();
        uuid::Uuid::parse_str(&command).map_err(|_| BAD)?;
        for _ in 0..310 {
            match result["state"].as_str() {
                Some("complete") => return result["exitCode"].as_u64().ok_or_else(|| BAD.into()),
                Some("running"|"pending") => sleep(Duration::from_secs(2)).await,
                _ => break,
            }
            result = self.call(self.request(Method::GET,&format!("{url}/{command}"))?).await?;
        }
        Err("A setup command failed in the Cubicle Box.".into())
    }

    pub(super) async fn launch(&self, path: &str) -> Result<(), String> {
        self.command(path,&["sudo","python3","/root/box/supervise.py","--detach"]).await
    }

    pub async fn create(&self, id: &str, session: &[u8], key: &[u8], edge: &str) -> Result<String, String> {
        let item = self.call(self.request(Method::POST,"/boxes")?.header("Idempotency-Key",id).json(&json!({
            "labels":{"wavex":id},"size":"default","baseImage":"debian-cloud","pauseOnIdleSeconds":900,"wait":true
        }))).await?;
        let path = self.settle(id,item,"running").await?;
        for (file,script) in scripts() { self.upload(&path,file,script.as_bytes()).await?; }
        self.command(&path,&["sudo","sh","/tmp/prepare"]).await?;
        self.command(&path,&["sudo","sh","/tmp/install",edge,env!("CARGO_PKG_VERSION")]).await?;
        self.command(&path,&["sudo","install","-m","600","/tmp/supervise.py","/root/box/supervise.py"]).await?;
        for (file,bytes) in [("link",key),("session",session)] {
            self.install_private(&path, file, bytes).await?;
        }
        Ok(path)
    }

    async fn install_private(&self, path: &str, file: &str, bytes: &[u8]) -> Result<(), String> {
        let from = format!("/home/cubicle/.wavex-{file}");
        self.upload(path, &from, bytes).await?;
        let installed = self.command(path, &["sudo","install","-m","600",&from,&format!("/root/box/{file}")]).await;
        let cleanup = self.command(path, &["rm",&from]).await;
        installed.and(cleanup)
    }

    async fn boot(&self, id: &str) -> Result<String, String> {
        let item = self.find(id).await?.ok_or("The Cubicle Box is missing.")?;
        let path = owned(&item, id)?;
        if item["state"] == "running" { return Ok(path); }
        let item = self.post(&format!("{path}/start"),json!({"wait":true})).await?;
        self.settle(id,item,"running").await
    }

    pub(super) async fn provisioned(&self, id: &str) -> Result<bool, String> {
        if self.find(id).await?.is_none() { return Ok(false); }
        let path = self.boot(id).await?;
        match self.exit_code(&path, &["sudo","python3","-c",ENROLLMENT,"installed-status"]).await? {
            0 => Ok(true),
            14 => Ok(false),
            _ => Err(ENROLLMENT_CHECK.into()),
        }
    }

    async fn enrollment_at(&self, path: &str) -> Result<u64, String> {
        let status = self.exit_code(path, &["sudo","python3","-c",ENROLLMENT,"status"]).await?;
        if status != 0 && enrollment_error(status).is_none() { return Err(ENROLLMENT_CHECK.into()); }
        Ok(status)
    }

    pub(super) async fn enrollment(&self, id: &str) -> Result<u64, String> {
        self.enrollment_at(&self.path(id).await?).await
    }

    pub(super) async fn retry(&self, id: &str, edge: &dyn SandboxEdge, parent: &str) -> Result<(), String> {
        let path = self.boot(id).await?;
        if self.enrollment_at(&path).await? != 0 {
            let code = edge.issue(id, parent, "").await?;
            self.install_private(&path, "renew", code.as_bytes()).await?;
            self.command(&path, &["sudo","python3","-c",ENROLLMENT,"renew"]).await?;
        }
        self.launch(&path).await
    }

    pub async fn start(&self, id: &str) -> Result<(), String> {
        let path = self.boot(id).await?;
        self.launch(&path).await
    }

    pub async fn preview(&self, id: &str) -> Result<BoxEndpoint, String> {
        let path = self.path(id).await?;
        let preview = self.post(&format!("{path}/previews"),json!({"port":PORT})).await?;
        let host = preview["url"].as_str().and_then(|v| v.strip_prefix("https://")).ok_or(BAD)?;
        let token = preview["token"].as_str().filter(|s| s.starts_with("cbp_")).ok_or(BAD)?;
        Ok(BoxEndpoint::WebSocket { url: format!("wss://{host}"), headers: vec![("X-Cubicle-Preview-Token".into(),token.into())] })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt,AsyncWriteExt};

    async fn double(path: PathBuf, steps: Vec<(&'static str, u16, Value)>) -> (Cubicle,tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let mut api = Cubicle::new(path);
        api.client = Client::builder().no_proxy().build().unwrap();
        api.base = format!("http://{}/v1",listener.local_addr().unwrap());
        let task = tokio::spawn(async move {
            for (route,status,reply) in steps {
                let (mut socket,_) = listener.accept().await.unwrap();
                let mut bytes = vec![];
                while !bytes.ends_with(b"\r\n\r\n") {
                    bytes.push(socket.read_u8().await.unwrap());
                }
                let head = String::from_utf8(bytes).unwrap().to_lowercase();
                assert!(head.starts_with(route));
                assert!(head.contains("authorization: bearer cbk_"));
                if head.starts_with("post ") || head.starts_with("put ") {
                    let len = head.lines().find_map(|s| s.strip_prefix("content-length: ")).unwrap().parse().unwrap();
                    let mut body = vec![0;len];
                    socket.read_exact(&mut body).await.unwrap();
                    if route == "post /v1/boxes " {
                        assert!(head.contains("idempotency-key: sbx-a"));
                        assert_eq!(serde_json::from_slice::<Value>(&body).unwrap(), json!({
                        "labels":{"wavex":"sbx-a"},"size":"default","baseImage":"debian-cloud",
                        "pauseOnIdleSeconds":900,"wait":true
                        }));
                    } else if route.ends_with("/commands ") {
                        assert!(head.contains("idempotency-key:"));
                        let request: Value = serde_json::from_slice(&body).unwrap();
                        assert!(request["argv"].is_array() && request["env"].is_null());
                        assert!(!request.to_string().contains("fixture"));
                    } else if head.starts_with("put ") {
                        assert!(head.contains("content-type: application/octet-stream"));
                        if head.lines().next().unwrap().contains(".wavex-renew") {
                            assert!(body == b"org.user.sbx-a.code");
                        }
                    }
                }
                let body = if status == 204 { String::new() } else { reply.to_string() };
                let response = format!("HTTP/1.1 {status} Reply\r\nConnection: close\r\nRetry-After: 0\r\nContent-Type: application/json\r\nContent-Length: {}\r\n\r\n{body}",body.len());
                socket.write_all(response.as_bytes()).await.unwrap();
            }
        });
        (api,task)
    }

    #[tokio::test]
    async fn boxes_require_write_scope_and_do_not_return_server_messages() {
        let dir = tempfile::tempdir().unwrap();
        let (api,server) = double(dir.path().join("key"),vec![
            ("get /v1/me ",200,json!({"apiKey":{"scope":"read"}})),
            ("get /v1/me ",429,json!({"error":{"code":"rate_limited","message":"ignored"}})),
            ("get /v1/me ",200,json!({"apiKey":{"scope":"write"}})),
            ("post /v1/boxes ",409,json!({"error":{"code":"conflict","reason":"box_busy","message":"ignored"}})),
        ]).await;
        assert!(api.save("cbk_fixture").await.is_err());
        assert!(!api.state().connected);
        api.save("cbk_fixture").await.unwrap();
        assert!(api.state().connected);
        let message = api.create("sbx-a",&[],&[],"").await.unwrap_err();
        assert!(message.contains("busy") && !message.contains("ignored"));
        api.forget().unwrap();
        assert!(!api.state().connected);
        server.await.unwrap();
    }

    #[tokio::test]
    async fn boxes_create_upload_preview_pause_and_delete() {
        let dir = tempfile::tempdir().unwrap();
        let item = json!({"id":"00000000-0000-4000-8000-000000000001","labels":{"wavex":"sbx-a"},"state":"running"});
        let page = json!({"items":[item],"next":null});
        let find = "get /v1/boxes?label=wavex%3asbx-a ";
        let put = "put /v1/boxes/00000000-0000-4000-8000-000000000001/files?path=";
        let command = ("post /v1/boxes/00000000-0000-4000-8000-000000000001/commands ",202,
            json!({"id":"00000000-0000-4000-8000-000000000002","state":"complete","exitCode":0}));
        let mut steps = vec![
            ("get /v1/me ",200,json!({"apiKey":{"scope":"write"}})),
            ("post /v1/boxes ",200,item.clone()),
        ];
        for _ in 0..3 { steps.push((put,200,json!({}))); }
        for _ in 0..3 { steps.push(command.clone()); }
        for _ in 0..2 {
            steps.push((put,200,json!({})));
            steps.extend([command.clone(),command.clone()]);
        }
        let mut paused = item;
        paused["state"] = json!("paused");
        steps.extend([
            command,
            (find,200,page.clone()),
            ("post /v1/boxes/00000000-0000-4000-8000-000000000001/previews ",201,
                json!({"url":"https://preview.example.invalid","token":"cbp_fixture","port":PORT})),
            (find,200,page),
            ("post /v1/boxes/00000000-0000-4000-8000-000000000001/pause ",200,paused.clone()),
            (find,200,json!({"items":[paused],"next":null})),
            ("delete /v1/boxes/00000000-0000-4000-8000-000000000001?wait=true ",204,Value::Null),
        ]);
        let (api,server) = double(dir.path().join("key"),steps).await;
        api.save("cbk_fixture").await.unwrap();
        let path = api.create("sbx-a",b"fixture",&[0;32],"https://example.invalid").await.unwrap();
        api.launch(&path).await.unwrap();
        let BoxEndpoint::WebSocket { url,headers } = api.preview("sbx-a").await.unwrap() else { panic!() };
        assert_eq!(url,"wss://preview.example.invalid");
        assert!(headers.len() == 1 && headers[0].0 == "X-Cubicle-Preview-Token" && headers[0].1.starts_with("cbp_"));
        api.halt("sbx-a",false).await.unwrap();
        api.halt("sbx-a",true).await.unwrap();
        server.await.unwrap();
    }

    #[tokio::test]
    async fn boxes_refresh_only_unenrolled_guests_without_replacing_the_machine() {
        for enrolled in [false, true] {
            let dir = tempfile::tempdir().unwrap();
            let item = json!({"id":"00000000-0000-4000-8000-000000000001","labels":{"wavex":"sbx-a"},"state":"running"});
            let command = |exit: i32| ("post /v1/boxes/00000000-0000-4000-8000-000000000001/commands ", 202,
                json!({"id":"00000000-0000-4000-8000-000000000002","state":"complete","exitCode":exit}));
            let mut steps = vec![
                ("get /v1/me ", 200, json!({"apiKey":{"scope":"write"}})),
                ("get /v1/boxes?label=wavex%3asbx-a ", 200, json!({"items":[item],"next":null})),
                command(if enrolled { 0 } else { 12 }),
            ];
            if !enrolled {
                steps.push(("put /v1/boxes/00000000-0000-4000-8000-000000000001/files?path=%2fhome%2fcubicle%2f.wavex-renew", 200, json!({})));
                steps.extend([command(0), command(0), command(0)]);
            }
            steps.push(command(0));
            let (api, server) = double(dir.path().join("key"), steps).await;
            api.save("cbk_fixture").await.unwrap();
            let edge = crate::sandbox::FakeEdge::default();
            api.retry("sbx-a", &edge, "parent").await.unwrap();
            assert_eq!(edge.issued.lock().unwrap().len(), usize::from(!enrolled));
            server.await.unwrap();
        }
    }

    #[tokio::test]
    async fn boxes_report_an_enrollment_outage_without_guest_output() {
        let dir = tempfile::tempdir().unwrap();
        let item = json!({"id":"00000000-0000-4000-8000-000000000001","labels":{"wavex":"sbx-a"},"state":"running"});
        let (api, server) = double(dir.path().join("key"), vec![
            ("get /v1/me ", 200, json!({"apiKey":{"scope":"write"}})),
            ("get /v1/boxes?label=wavex%3asbx-a ", 200, json!({"items":[item],"next":null})),
            ("post /v1/boxes/00000000-0000-4000-8000-000000000001/commands ", 202,
                json!({"id":"00000000-0000-4000-8000-000000000002","state":"complete","exitCode":11})),
        ]).await;
        api.save("cbk_fixture").await.unwrap();
        let status = api.enrollment("sbx-a").await.unwrap();
        assert_eq!(enrollment_error(status), Some("The workspace service was unavailable when the Box tried to join."));
        assert_eq!(enrollment_error(0), None);
        server.await.unwrap();
    }

    #[tokio::test]
    async fn boxes_retry_capacity_and_surface_a_revoked_key() {
        let dir = tempfile::tempdir().unwrap();
        let find = "get /v1/boxes?label=wavex%3asbx-a ";
        let (api, server) = double(dir.path().join("key"), vec![
            ("get /v1/me ", 200, json!({"apiKey":{"scope":"write"}})),
            (find, 503, json!({"error":{"code":"capacity","message":"ignored"}})),
            (find, 200, json!({"items":[],"next":null})),
            (find, 401, json!({"error":{"code":"unauthenticated","message":"ignored"}})),
        ]).await;
        api.save("cbk_fixture").await.unwrap();
        assert!(!api.running("sbx-a").await.unwrap());
        assert_eq!(api.running("sbx-a").await.unwrap_err(), TOKEN);
        assert!(!api.state().connected);
        assert_eq!(api.state().reason.as_deref(), Some(TOKEN));
        server.await.unwrap();
    }

    #[tokio::test]
    async fn boxes_never_pause_or_delete_another_label() {
        let dir = tempfile::tempdir().unwrap();
        let page = json!({"items":[{"id":uuid::Uuid::new_v4().to_string(),"labels":{"wavex":"sbx-b"},"state":"running"}],"next":null});
        let (api,server) = double(dir.path().join("key"),vec![
            ("get /v1/me ",200,json!({"apiKey":{"scope":"write"}})),
            ("get /v1/boxes?label=wavex%3asbx-a ",200,page.clone()),
            ("get /v1/boxes?label=wavex%3asbx-a ",200,page),
        ]).await;
        api.save("cbk_fixture").await.unwrap();
        assert_eq!(api.halt("sbx-a",true).await.unwrap_err(),FOREIGN);
        assert_eq!(api.halt("sbx-a",false).await.unwrap_err(),FOREIGN);
        server.await.unwrap();
    }
}
