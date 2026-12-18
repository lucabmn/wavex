use super::*;

struct NoVault;

#[async_trait::async_trait]
impl wavex_rpc::TokenSource for NoVault {
    async fn token(&self) -> Result<String, wavex_rpc::TokenError> {
        panic!("A Box should never contact the vault")
    }
}

#[tokio::test]
async fn box_link_parent_supplies_files_and_keeps_claude_out_of_pi() {
    let dir = tempfile::tempdir().unwrap();
    let home = dir.path();
    let config = BrokerConfig {
        data_dir: home.join("data"), home: home.into(), github_api: String::new(),
        claude_config_dir: home.join(".claude"), claude_config_file: home.join(".claude.json"),
        claude_env_login: false, codex_env_login:false, github_repo:None, agents: AgentPaths::under(home),
        env_logins: Default::default(), install_missing:false, antigravity_ccpa_upstream:None,
    };
    let identity = RunnerIdentity::generate_for_test("org","user","guest","http://127.0.0.1:9");
    let mut broker = CredentialBroker::new(config, Arc::new(identity), Arc::new(NoVault));
    let grants = [
        (VaultProvider::Claude,json!({"claudeAiOauth":{"accessToken":"only-cli","refreshToken":"forbidden"}})),
        (VaultProvider::Codex,json!({"tokens":{"access_token":"access","refresh_token":"forbidden"}})),
        (VaultProvider::OpenrouterKey,json!({"key":"saved-key"})),
    ].into_iter().map(|(p, doc)| crate::box_link::grants::project(p,&doc).unwrap()).collect();
    Arc::get_mut(&mut broker.inner).unwrap().parent = Some(crate::box_link::Parent::fixture(grants));
    let plan = broker.plan(HarnessId::Pi).await;
    assert!(!plan.use_grants.iter().any(|(c,_)| c.vault == VaultProvider::Claude));
    assert!(plan.use_grants.iter().any(|(_,g)| g.access_token == "saved-key"));
    assert!(broker.prepare_claude().await.is_none());
    let claude = read_json(&broker.claude_credentials_file()).unwrap();
    assert_eq!(claude["claudeAiOauth"]["accessToken"], "only-cli");
    assert_eq!(claude["claudeAiOauth"]["refreshToken"], "");
    let codex = read_json(&broker.codex_home().await.unwrap().join("auth.json")).unwrap();
    assert_eq!(codex["tokens"]["access_token"],"access");
    assert_eq!(codex["tokens"]["refresh_token"],"");
}
