use super::*;

    #[test]
    fn keyless_local_model_saves_with_unconfigured_search_and_without_credentials_file() {
        let root = std::env::temp_dir().join(crate::media::visual_artifacts::new_id());
        let path = root.join("providers.yml");
        write_yaml_atomic(&path, &json!([
            {"id":"llm-pi-ai","config":{"providers":{
                "deepseek":{"baseURL":"https://api.deepseek.com/v1","api":"openai-completions","models":[{"id":"deepseek-flash"}]}
            }}},
            {"id":"agent-default-model","config":{"provider":"deepseek","model":"deepseek-flash"}}
        ])).unwrap();
        write_yaml_atomic(&generation_settings_path(&path), &json!({"web_search_provider":"deepseek"})).unwrap();
        let view = settings_view(&load_config(&path).unwrap(), disk_revision(&path).unwrap());
        let mut providers = view["providers"].as_array().unwrap().clone();
        providers.push(json!({"id":"qwen-local","url":"http://127.0.0.1:12888/v1","api_type":"openai-completions","models":["customer-qwen3-vl-32b"]}));
        let edit = json!({"revision":view["revision"],"providers":providers,
            "web_search_provider":"deepseek","orchestrator_provider":"qwen-local","orchestrator_model":"customer-qwen3-vl-32b"});
        save_settings(&path, serde_json::from_value(edit).unwrap()).unwrap().unwrap();
        let saved = load_config(&path).unwrap();
        assert_eq!(saved.orchestrator_provider.as_deref(), Some("qwen-local"));
        assert!(saved.providers["qwen-local"].api_key.is_empty());
        assert!(saved.providers["qwen-local"].api_key_ref.is_none());
        assert!(!credentials_path(&path).exists(), "no dummy key or credentials file is required");
        assert!(web_search_credentials(&path).unwrap_err().to_string().contains("WEB_NOT_CONFIGURED"));
        // Search stays unavailable until configured, but further model edits still save.
        let view = settings_view(&saved, disk_revision(&path).unwrap());
        let edit = json!({"revision":view["revision"],"providers":view["providers"],
            "web_search_provider":"", "orchestrator_provider":"qwen-local","orchestrator_model":"customer-qwen3-vl-32b"});
        save_settings(&path, serde_json::from_value(edit).unwrap()).unwrap().unwrap();
        assert!(load_config(&path).unwrap().web_search_provider.is_none());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn web_search_credentials_are_explicit_independent_and_preserved_by_other_settings_edits() {
        let root = std::env::temp_dir().join(crate::media::visual_artifacts::new_id());
        let path = root.join("profiles/web/cordis.patch.yml");
        write_yaml_atomic(&path,&json!([
            {"id":"llm-pi-ai","config":{"providers":{
                "main":{"baseURL":"https://main.example/v1","api":"openai-completions","apiKeyEnv":"MAIN_KEY","models":[{"id":"main-model"}]},
                "search-a":{"baseURL":"https://api.deepseek.com/v1","api":"openai-completions","apiKeyEnv":"SEARCH_A_KEY","models":[{"id":"deepseek-flash"}]},
                "search-b":{"baseURL":"https://api.deepseek.com/v1","api":"openai-completions","apiKeyEnv":"SEARCH_B_KEY","models":[{"id":"deepseek-flash"}]}
            }}},
            {"id":"agent-default-model","config":{"provider":"main","model":"main-model"}}
        ])).unwrap();
        write_yaml_atomic(&credentials_path(&path),&json!({"version":1,"refs":{"MAIN_KEY":"main-secret","SEARCH_A_KEY":"a-secret","SEARCH_B_KEY":"b-secret"},"records":{}})).unwrap();
        assert!(web_search_credentials(&path).unwrap_err().to_string().contains("WEB_NOT_CONFIGURED"));
        // The AI is told before it plans around web, not after the first call fails.
        assert!(crate::server::builtin_plugins::web::setup_needed(&path).unwrap().contains("专用模型 → 联网搜索 → 搜索凭据"));
        let initial=load_config(&path).unwrap();
        let view=settings_view(&initial,disk_revision(&path).unwrap());
        assert!(!view.to_string().contains("a-secret"));
        let edit=|selection:Option<&str>,main:&str,model:&str| {
            let latest=settings_view(&load_config(&path).unwrap(),disk_revision(&path).unwrap());
            let mut value=json!({"revision":latest["revision"],"providers":latest["providers"],"orchestrator_provider":main,"orchestrator_model":model});
            if let Some(id)=selection { value["web_search_provider"]=json!(id); }
            serde_json::from_value::<SettingsEdit>(value).unwrap()
        };
        save_settings(&path,edit(Some("search-b"),"main","main-model")).unwrap().unwrap();
        assert_eq!(web_search_credentials(&path).unwrap(),("search-b".into(),"b-secret".into()));
        assert!(crate::server::builtin_plugins::web::setup_needed(&path).is_none());
        assert_eq!(load_config(&path).unwrap().orchestrator_provider.as_deref(),Some("main"));
        // Switching the conversation's provider must not switch the search key.
        save_settings(&path,edit(None,"search-a","deepseek-flash")).unwrap().unwrap();
        assert_eq!(web_search_credentials(&path).unwrap().0,"search-b");
        assert!(save_settings(&path,edit(Some("main"),"search-a","deepseek-flash")).unwrap_err().to_string().contains("WEB_PROVIDER_UNSUPPORTED"));
        assert_eq!(web_search_credentials(&path).unwrap().0,"search-b");
        save_settings(&path,edit(Some(""),"main","main-model")).unwrap().unwrap();
        assert!(web_search_credentials(&path).unwrap_err().to_string().contains("WEB_NOT_CONFIGURED"));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn configuration_lives_in_the_apps_own_directory() {
        let vars = |pairs: &'static [(&'static str, &'static str)]| move |name: &str| pairs.iter().find(|(key, _)| *key == name).map(|(_, value)| std::ffi::OsString::from(value));
        assert_eq!(config_dir_from(vars(&[("HOME", "/home/u")]), false), std::path::PathBuf::from("/home/u/.config/grow"));
        assert_eq!(config_dir_from(vars(&[("HOME", "/home/u"), ("XDG_CONFIG_HOME", "/x")]), false), std::path::PathBuf::from("/x/grow"));
        assert_eq!(config_dir_from(vars(&[("HOME", "/home/u"), ("GROW_CONFIG_DIR", "/custom")]), false), std::path::PathBuf::from("/custom"));
        assert_eq!(config_dir_from(vars(&[("APPDATA", "C:/Users/u/AppData/Roaming")]), true), std::path::PathBuf::from("C:/Users/u/AppData/Roaming").join("grow"));
        assert_eq!(config_dir_from(vars(&[("HOME", "/home/u"), ("DSH_HOME", "/home/u/.dsh")]), false), std::path::PathBuf::from("/home/u/.config/grow"));
        assert_eq!(credentials_path(std::path::Path::new("/c/grow/providers.yml")), std::path::PathBuf::from("/c/grow/credentials.yaml"));
    }

    #[test]
    fn a_dsh_configuration_is_copied_once_and_left_untouched() {
        let root = std::env::temp_dir().join(crate::media::visual_artifacts::new_id());
        let home = root.join("dsh");
        let target = root.join("grow");
        std::fs::create_dir_all(home.join("profiles/web")).unwrap();
        std::fs::write(home.join("profiles/web/cordis.patch.yml"), "- id: llm-pi-ai\n").unwrap();
        std::fs::write(home.join("profiles/web/agent-generation.yml"), "bash_path: /bin/bash\n").unwrap();
        std::fs::write(home.join("profiles/web/skill-packages.json"), "[]").unwrap();
        std::fs::write(home.join(".credentials.yaml"), "version: 1\n").unwrap();
        std::fs::write(home.join("settings.yaml"), "dsh only").unwrap();
        assert_eq!(import_dsh_config_from(&target, &home).unwrap(), Some(home.clone()));
        for (name, content) in [("providers.yml", "- id: llm-pi-ai\n"), ("agent-generation.yml", "bash_path: /bin/bash\n"), ("skill-packages.json", "[]"), ("credentials.yaml", "version: 1\n")] {
            assert_eq!(std::fs::read_to_string(target.join(name)).unwrap(), content, "{name}");
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(std::fs::metadata(target.join(name)).unwrap().permissions().mode() & 0o777, 0o600, "{name}");
            }
        }
        assert!(!target.join("settings.yaml").exists() && !target.join(".env").exists());
        assert!(std::fs::read_dir(&target).unwrap().all(|entry| !entry.unwrap().file_name().to_string_lossy().ends_with(".tmp")));
        std::fs::write(target.join("providers.yml"), "- id: changed\n").unwrap();
        std::fs::write(home.join("profiles/web/cordis.patch.yml"), "- id: newer dsh\n").unwrap();
        assert_eq!(import_dsh_config_from(&target, &home).unwrap(), None, "imported only once");
        assert_eq!(std::fs::read_to_string(target.join("providers.yml")).unwrap(), "- id: changed\n");
        assert_eq!(std::fs::read_to_string(home.join(".credentials.yaml")).unwrap(), "version: 1\n", "DSH files stay as they were");
        assert_eq!(import_dsh_config_from(&root.join("empty"), &root.join("no-dsh")).unwrap(), None);
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn retired_role_settings_are_not_executed_or_exposed_and_saved_files_survive() {
        let root = std::env::temp_dir().join(crate::media::visual_artifacts::new_id());
        let path = root.join("profiles/web/cordis.patch.yml");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        write_yaml_atomic(&path,&json!([
            {"id":"llm-pi-ai","config":{"providers":{"test":{"baseURL":"http://localhost:1/v1","api":"openai-completions","models":[{"id":"m"}]}}}},
            {"id":"agent-default-model","config":{"provider":"test","model":"m"}}
        ])).unwrap();
        write_yaml_atomic(
            &credentials_path(&path),
            &json!({"version":1,"refs":{},"records":{}}),
        )
        .unwrap();
        let retired = path.with_file_name("codex-workspace-observer.yml");
        let original = "enabled: true\nprovider: no-longer-installed\nmodel: old-model\n";
        std::fs::write(&retired, original).unwrap();
        let preserved = json!({"provider":"also-retired","model":"old-context-model"});
        write_yaml_atomic(
            &generation_settings_path(&path),
            &json!({"context_agent":preserved,"unrecognized_field":{"keep":true}}),
        )
        .unwrap();
        let loaded = load_config(&path).unwrap();
        let catalog = catalog_view(&loaded);
        assert!(catalog["defaults"].get("observer").is_none());
        assert!(catalog["defaults"].get("context_agent").is_none());
        let edit:SettingsEdit=serde_json::from_value(json!({"revision":disk_revision(&path).unwrap(),"providers":[{"id":"test","url":"http://localhost:1/v1","models":["m"]}],"orchestrator_provider":"test","orchestrator_model":"m"})).unwrap();
        save_settings(&path, edit).unwrap().unwrap();
        assert_eq!(std::fs::read_to_string(&retired).unwrap(), original);
        let saved = read_yaml(&generation_settings_path(&path), json!({})).unwrap();
        assert_eq!(saved["context_agent"], preserved);
        assert_eq!(saved["unrecognized_field"], json!({"keep":true}));
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn image_probe_evidence_is_persisted_and_bound_to_the_saved_route() {
        let root = std::env::temp_dir().join(format!(
            "codex-image-config-{}",
            crate::media::visual_artifacts::new_id()
        ));
        let path = root.join("profiles/web/cordis.patch.yml");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        let mut patch = json!([{"id":"llm-pi-ai","config":{"providers":{"test":{"baseURL":"https://first.example/v1","api":"openai-completions","models":[{"id":"m"}]}}}},
            {"id":"agent-default-model","config":{"provider":"test","model":"m"}}]);
        write_yaml_atomic(&path, &patch).unwrap();
        let generation = generation_settings_path(&path);
        write_yaml_atomic(&generation, &json!({"custom_setting":"retain me"})).unwrap();
        let report = json!({"status":"verified","capability":"supported","request":{"contains_image_content":true},
            "route_fingerprint":crate::media::visual_probe::route_fingerprint("https://first.example/v1","m"),"response_body":"image-only challenge passed"});
        let original = disk_revision(&path).unwrap();
        let (_, revision) = persist_image_probe(&path, &original, "test", "m", &report).unwrap();
        assert_ne!(revision, original);
        assert_eq!(
            read_yaml(&generation, json!({})).unwrap()["custom_setting"],
            "retain me"
        );
        let config = load_config(&path).unwrap();
        let capability = &config.model_capabilities["test"]["m"];
        assert_eq!(
            capability.image_input,
            crate::media::visual_artifacts::ImageCapability::Supported
        );
        assert_eq!(capability.image_probe.as_ref().unwrap(), &report);
        assert!(
            persist_image_probe(&path, &original, "test", "m", &report).is_err(),
            "stale revisions cannot overwrite settings"
        );
        patch[0]["config"]["providers"]["test"]["api"] = json!("anthropic-messages");
        write_yaml_atomic(&path, &patch).unwrap();
        assert_eq!(
            load_config(&path).unwrap().model_capabilities["test"]["m"].image_input,
            crate::media::visual_artifacts::ImageCapability::Unknown,
            "a Chat Completions probe cannot verify another protocol"
        );
        patch[0]["config"]["providers"]["test"]["api"] = json!("openai-completions");
        patch[0]["config"]["providers"]["test"]["baseURL"] = json!("https://second.example/v1");
        write_yaml_atomic(&path, &patch).unwrap();
        assert_eq!(
            catalog_view(&load_config(&path).unwrap())["models"][0]["verification"]["image_input"],
            "unverified"
        );
        assert_eq!(
            load_config(&path).unwrap().model_capabilities["test"]["m"].image_input,
            crate::media::visual_artifacts::ImageCapability::Unknown
        );
        let edit:SettingsEdit=serde_json::from_value(json!({"revision":disk_revision(&path).unwrap(),"providers":[{"id":"test","url":"https://second.example/v1","api_type":"openai-completions","models":["other"],
            "model_capabilities":{"other":{"image_input":"supported","image_probe":report}}}]})).unwrap();
        assert!(
            save_settings(&path, edit)
                .unwrap_err()
                .to_string()
                .contains("verify image input"),
            "UI payloads cannot manufacture support evidence"
        );
        let _ = std::fs::remove_dir_all(root);
    }
    #[test]
    fn pwsh_settings_preserve_unchanged_without_probe_and_allow_clear() {
        let root = std::env::temp_dir().join(crate::media::visual_artifacts::new_id());
        let path = root.join("profiles/web/cordis.patch.yml");
        let selected = root.join("not-installed/pwsh.exe");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        write_yaml_atomic(&path, &json!([])).unwrap();
        write_yaml_atomic(&credentials_path(&path), &json!({"version":1,"refs":{},"records":{}})).unwrap();
        write_yaml_atomic(&generation_settings_path(&path), &json!({"pwsh_path":selected,"other":{"keep":true}})).unwrap();
        let mut payload = json!({"revision":disk_revision(&path).unwrap(),"providers":[],"orchestrator_provider":null,"orchestrator_model":null});
        let (saved, revision) = save_settings(&path, serde_json::from_value(payload.clone()).unwrap()).unwrap().unwrap();
        assert_eq!(saved.pwsh_path.as_ref(), Some(&selected));
        // Re-saving an unchanged executable must not launch it, even when absent.
        payload["pwsh_path"] = json!(selected);
        payload["revision"] = json!(revision);
        let (saved, revision) = save_settings(&path, serde_json::from_value(payload.clone()).unwrap()).unwrap().unwrap();
        assert_eq!(settings_view(&saved, revision.clone())["pwsh_path"], json!(selected));
        payload["pwsh_path"] = json!("");
        payload["revision"] = json!(revision);
        save_settings(&path, serde_json::from_value(payload.clone()).unwrap()).unwrap().unwrap();
        assert!(load_config(&path).unwrap().pwsh_path.is_none());
        payload["pwsh_path"] = json!("relative/pwsh.exe");
        payload["revision"] = json!(disk_revision(&path).unwrap());
        assert!(save_settings(&path, serde_json::from_value(payload).unwrap()).unwrap_err().to_string().contains("absolute"));
        assert_eq!(read_yaml(&generation_settings_path(&path), json!({})).unwrap()["other"]["keep"], true);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn bash_settings_roundtrip_preserve_omitted_clear_and_reject_invalid() {
        let root = std::env::temp_dir().join(crate::media::visual_artifacts::new_id());
        let path = root.join("profiles/web/cordis.patch.yml");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        write_yaml_atomic(&path, &json!([])).unwrap();
        write_yaml_atomic(&credentials_path(&path), &json!({"version":1,"refs":{},"records":{}})).unwrap();
        write_yaml_atomic(&generation_settings_path(&path), &json!({"unrelated_setting":{"keep":true}})).unwrap();
        let bash = if cfg!(windows) { root.join("Git with spaces/bin/bash.exe") } else { root.join("bash with spaces") };
        std::fs::create_dir_all(bash.parent().unwrap()).unwrap();
        std::fs::write(&bash, b"validation fixture, never executed").unwrap();
        #[cfg(windows)]
        {
            let inner = root.join("Git with spaces/usr/bin/bash.exe");
            std::fs::create_dir_all(inner.parent().unwrap()).unwrap();
            std::fs::write(inner, b"inner bash fixture").unwrap();
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&bash, std::fs::Permissions::from_mode(0o755)).unwrap();
        }
        let bash = crate::tools::shell_environment::validate_bash_path(bash.to_str().unwrap()).unwrap().unwrap();
        let mut payload = json!({"revision":disk_revision(&path).unwrap(),"providers":[],"orchestrator_provider":null,"orchestrator_model":null,"bash_path":bash});
        let (saved, revision) = save_settings(&path, serde_json::from_value(payload.clone()).unwrap()).unwrap().unwrap();
        assert_eq!(saved.bash_path.as_ref(), Some(&bash));
        assert_eq!(settings_view(&saved, revision.clone())["bash_path"], json!(bash));
        assert_eq!(crate::tools::shell_environment::read_bash_path(&path).unwrap(), Some(bash.clone()));
        assert_eq!(read_yaml(&generation_settings_path(&path), json!({})).unwrap()["unrelated_setting"]["keep"], true);
        // Omitted fields from other settings clients preserve this local choice.
        payload.as_object_mut().unwrap().remove("bash_path");
        payload["revision"] = json!(revision);
        save_settings(&path, serde_json::from_value(payload.clone()).unwrap()).unwrap().unwrap();
        assert_eq!(load_config(&path).unwrap().bash_path, Some(bash));
        let original = std::fs::read(generation_settings_path(&path)).unwrap();
        payload["revision"] = json!(disk_revision(&path).unwrap());
        payload["bash_path"] = json!("relative/not-bash");
        assert!(save_settings(&path, serde_json::from_value(payload.clone()).unwrap()).unwrap_err().to_string().contains("absolute"));
        assert_eq!(std::fs::read(generation_settings_path(&path)).unwrap(), original);
        // Empty input restores discovery and changes the existing revision fence.
        let stale = payload["revision"].clone();
        payload["bash_path"] = json!("");
        save_settings(&path, serde_json::from_value(payload.clone()).unwrap()).unwrap().unwrap();
        assert!(load_config(&path).unwrap().bash_path.is_none());
        assert!(crate::tools::shell_environment::read_bash_path(&path).unwrap().is_none());
        payload["revision"] = stale;
        assert!(save_settings(&path, serde_json::from_value(payload).unwrap()).unwrap().is_err());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn dedicated_model_settings_roundtrip_preserve_omitted_and_clear_explicitly() {
        let root = std::env::temp_dir().join(crate::media::visual_artifacts::new_id());
        let path = root.join("profiles/web/cordis.patch.yml");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        write_yaml_atomic(&path,&json!([{"id":"llm-pi-ai","config":{"providers":{"test":{"baseURL":"http://localhost:1/v1","api":"openai-completions","models":[{"id":"m","maxTokens":65536}],"contextRequestOptions":{"m":{"chat_template_kwargs":{"enable_thinking":false}}}}}}},{"id":"agent-default-model","config":{"provider":"test","model":"m"}}])).unwrap();
        write_yaml_atomic(
            &credentials_path(&path),
            &json!({"version":1,"refs":{},"records":{}}),
        )
        .unwrap();
        let mut payload = json!({"revision":disk_revision(&path).unwrap(),"providers":[{"id":"test","url":"http://localhost:1/v1","models":["m","gpt-6.1-sol"]}],"orchestrator_provider":"test","orchestrator_model":"m","visual_tool":{"model":"gpt-6.1-sol","reasoning_effort":"medium"},"delegate_agent":{"model":"m","reasoning_effort":"medium"}});
        payload["plugin_models"] =
            json!({"ppt-master":[{"provider":"test","model":"gpt-6.1-sol"}]});
        payload["plugin_generation"] =
            json!({"ppt-master":{"reasoning_effort":"low","visual_reasoning_effort":"low"}});
        save_settings(&path, serde_json::from_value(payload.clone()).unwrap())
            .unwrap()
            .unwrap();
        let loaded = load_config(&path).unwrap();
        assert_eq!(loaded.delegate_agent.model.as_deref(), Some("m"));
        assert_eq!(
            loaded.delegate_agent.reasoning_effort.as_deref(),
            Some("medium")
        );
        assert_eq!(
            loaded.plugin_generation["ppt-master"]
                .reasoning_effort
                .as_deref(),
            Some("low")
        );
        let scoped = restricted_config(&loaded, "ppt-master").unwrap();
        assert_eq!(scoped.visual_tool.reasoning_effort.as_deref(), Some("low"));
        assert_eq!(
            loaded.visual_tool.reasoning_effort.as_deref(),
            Some("medium")
        );
        let mut unrestricted = loaded.clone();
        unrestricted.plugin_models.clear();
        assert_eq!(
            restricted_config(&unrestricted, "ppt-master")
                .unwrap()
                .reasoning_effort
                .as_deref(),
            Some("low")
        );
        assert_eq!(
            restricted_config(&unrestricted, "unrelated")
                .unwrap()
                .reasoning_effort,
            loaded.reasoning_effort
        );
        assert_eq!(
            catalog_view(&scoped)["defaults"]["plugin_generation"]["ppt-master"]["reasoning_effort"],
            "low"
        );
        assert_eq!(
            loaded.providers["test"].extra["contextRequestOptions"]["m"]["chat_template_kwargs"]["enable_thinking"],
            false
        );
        assert_eq!(
            plugin_catalog_view(&loaded, "ppt-master")["models"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        let mut invalid = payload.clone();
        invalid["revision"] = json!(disk_revision(&path).unwrap());
        invalid["plugin_models"]["ppt-master"][0]["model"] = json!("unregistered");
        assert!(
            save_settings(&path, serde_json::from_value(invalid).unwrap())
                .unwrap_err()
                .to_string()
                .contains("未在可用模型目录中登记")
        );
        let mut invalid = payload.clone();
        invalid["revision"] = json!(disk_revision(&path).unwrap());
        invalid["providers"][0]["models"] = json!(["m"]);
        assert!(
            save_settings(&path, serde_json::from_value(invalid).unwrap())
                .unwrap_err()
                .to_string()
                .contains("not in provider")
        );
        let mut invalid = payload.clone();
        invalid["revision"] = json!(disk_revision(&path).unwrap());
        invalid["visual_tool"]["provider"] = json!("missing");
        assert!(
            save_settings(&path, serde_json::from_value(invalid).unwrap())
                .unwrap_err()
                .to_string()
                .contains("provider is unavailable")
        );
        // Saving settings keeps the model entry, so its declared limit survives.
        assert_eq!(loaded.providers["test"].max_output_tokens["m"], 65536);
        assert_eq!(
            loaded.visual_tool.reasoning_effort.as_deref(),
            Some("medium")
        );
        payload["revision"] = json!(disk_revision(&path).unwrap());
        payload.as_object_mut().unwrap().remove("visual_tool");
        payload.as_object_mut().unwrap().remove("plugin_models");
        save_settings(&path, serde_json::from_value(payload.clone()).unwrap())
            .unwrap()
            .unwrap();
        payload["revision"] = json!(disk_revision(&path).unwrap());
        payload["visual_tool"] = json!({});
        save_settings(&path, serde_json::from_value(payload).unwrap())
            .unwrap()
            .unwrap();
        let cleared = load_config(&path).unwrap();
        assert_eq!(
            plugin_catalog_view(&cleared, "ppt-master")["models"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert_eq!(cleared.visual_tool, Default::default());
        assert_eq!(cleared.orchestrator_model.as_deref(), Some("m"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn model_entry_declared_levels_reach_the_catalog_and_the_settings_view() {
        let root = std::env::temp_dir().join(crate::media::visual_artifacts::new_id());
        let path = root.join("profiles/web/cordis.patch.yml");
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        write_yaml_atomic(&path, &json!([
            {"id":"llm-pi-ai","config":{"providers":{
                "deepseek":{"baseURL":"https://api.deepseek.com/v1","api":"openai-completions","models":[
                    {"id":"deepseek-flash","contextWindow":1048576,"maxTokens":393216,
                     "reasoningEfforts":{"low":"low","high":"high","max":"max","false":null,"minimal":"minimal"},
                     "cost":{"longContextThreshold":272000,"input":1.0,"output":2.0,"cacheRead":0.02,"currency":"CNY","timeOfUse":"deepseek-cn","offPeakMultiplier":0.5}}
                ]},
                "subapi":{"baseURL":"http://relay.example/v1","api":"openai-completions","models":[
                    {"id":"gpt-6.1-sol","contextWindow":1050000,"maxTokens":128000,
                     "reasoningEfforts":{"none":"none","low":"low","medium":"medium","high":"high","xhigh":"xhigh","max":"max"}}
                ]}
            }}},
            {"id":"agent-default-model","config":{"provider":"deepseek","model":"deepseek-flash"}}
        ])).unwrap();
        write_yaml_atomic(
            &credentials_path(&path),
            &json!({"version":1,"refs":{},"records":{}}),
        )
        .unwrap();
        write_yaml_atomic(
            &generation_settings_path(&path),
            &json!({"model_capabilities":{"deepseek":{"deepseek-flash":{"reasoning_efforts":[],"image_input":"unknown"}}}}),
        )
        .unwrap();
        let loaded = load_config(&path).unwrap();
        let mut state = crate::server::agent_service::tests::test_state(&root, "127.0.0.1:1".parse().unwrap());
        apply_agent_config(&mut state, &loaded);
        assert_eq!(crate::model::model_settings::long_context_threshold(&state, "deepseek-flash"), Some(272_000));
        let counts = crate::model::model_transport::UsageCounts { total_input: 1_000_000, cache_read: 1_000_000, ..Default::default() };
        let at = "2026-11-09T04:00:00Z".parse().unwrap();
        let cost = crate::model::model_settings::request_cost(&state, "deepseek-flash", counts, at).unwrap();
        assert_eq!(cost.cost_amount, 0.01);
        assert_eq!(cost.pricing_tier, "off_peak");
        assert_eq!(serde_json::to_value(cost).unwrap()["cost_currency"], "CNY");
        let mut subapi = state.clone();
        subapi.provider_name = "subapi".into();
        // Known models without an explicit `cost` block automatically inherit built-in
        // pricing from `config/model-presets.json` (while explicit `providers.yml` cost
        // above still wins), and unknown local models remain unpriced (`None`).
        let sub_cost = crate::model::model_settings::request_cost(&subapi, "gpt-6.1-sol", counts, at).unwrap();
        assert!((sub_cost.cost_amount - 0.20).abs() < 1e-12, "expected 1M cache_read * $0.10 * 2x long_context = $0.20, got {}", sub_cost.cost_amount);
        assert_eq!(sub_cost.pricing_tier, "long_context");
        assert!(crate::model::model_settings::request_cost(&subapi, "custom-unpriced-model", counts, at).is_none());
        // An entry that names its levels is selectable without repeating them;
        // `false` and `minimal` fold onto levels the host can save.
        assert_eq!(
            loaded.model_capabilities["deepseek"]["deepseek-flash"].reasoning_efforts,
            vec!["none", "low", "high", "max"]
        );
        let view = catalog_view(&loaded);
        assert_eq!(view["models"][0]["context_window"], 1_048_576);
        assert_eq!(view["models"][0]["capabilities"]["reasoning_efforts"], json!(["none","low","high","max"]));
        assert_eq!(view["models"][1]["capabilities"]["reasoning_efforts"], json!(["none","low","medium","high","xhigh","max"]));
        assert_eq!(view["models"][1]["max_output_tokens"], 128_000);
        // Generation settings still win when they name their own levels.
        let mut generation = read_yaml(&generation_settings_path(&path), json!({})).unwrap();
        generation["model_capabilities"]["deepseek"]["deepseek-flash"]["reasoning_efforts"] =
            json!(["high"]);
        write_yaml_atomic(&generation_settings_path(&path), &generation).unwrap();
        let narrowed = load_config(&path).unwrap();
        assert_eq!(
            narrowed.model_capabilities["deepseek"]["deepseek-flash"].reasoning_efforts,
            vec!["high"]
        );
        let settings = settings_view(&loaded, "rev".into());
        let deepseek = settings["providers"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["id"] == "deepseek")
            .unwrap();
        assert_eq!(
            deepseek["model_capabilities"]["deepseek-flash"]["reasoning_efforts"],
            json!(["none","low","high","max"])
        );
        // A level list written by hand in the generation settings folds too,
        // otherwise the screen would offer a level its own save rejects.
        let mut aliased = read_yaml(&generation_settings_path(&path), json!({})).unwrap();
        aliased["model_capabilities"]["deepseek"]["deepseek-flash"]["reasoning_efforts"] =
            json!(["minimal", "nano", "false"]);
        write_yaml_atomic(&generation_settings_path(&path), &aliased).unwrap();
        let folded = load_config(&path).unwrap();
        assert_eq!(
            folded.model_capabilities["deepseek"]["deepseek-flash"].reasoning_efforts,
            vec!["none", "low"]
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn model_catalog_projects_registered_models_and_keeps_credentials_private() {
        let mut config: AiProxyConfig = serde_json::from_value(json!({
            "orchestrator_provider":"route", "orchestrator_model":"m",
            "visual_tool":{"provider":"route","model":"m"},
            "providers":{"route":{"url":"https://private.example/v1","api_key":"secret-value","api_key_ref":"PRIVATE_ENV","model_map":{"m":"upstream-m"},"api_type":"openai-completions","displayName":"My route"}},
            "model_capabilities":{"route":{"m":{"reasoning_efforts":["low","medium"],"image_input":"unknown","image_probe":{"status":"unverified","response_body":"private-response"}}}}
        })).unwrap();
        config
            .providers
            .get_mut("route")
            .unwrap()
            .model_metadata
            .insert(
                "m".into(),
                json!({"name":"Visible model","contextWindow":500000}),
            );
        config
            .providers
            .get_mut("route")
            .unwrap()
            .max_output_tokens
            .insert("m".into(), 65536);
        let view = catalog_view(&config);
        assert_eq!(view["models"].as_array().unwrap().len(), 1);
        assert_eq!(view["models"][0]["name"], "Visible model");
        assert_eq!(view["models"][0]["context_window"], 500000);
        assert_eq!(view["models"][0]["max_output_tokens"], 65536);
        let root = std::env::temp_dir().join(format!(
            "catalog-budget-{}",
            crate::server::agent_service::uuid_like()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let mut state =
            crate::server::agent_service::tests::test_state(&root, "127.0.0.1:1".parse().unwrap());
        apply_agent_config(&mut state, &config);
        // The model entry's declared window is what a request may use; only a
        // model that declares nothing falls back to the conservative default.
        assert_eq!(
            crate::model::model_settings::context_window(&state, "upstream-m"),
            500_000
        );
        assert_eq!(
            crate::model::model_settings::context_window(&state, "m"),
            500_000
        );
        assert_eq!(
            crate::model::model_settings::context_window(&state, "undeclared"),
            crate::context::context_window::MAX_TOKENS
        );
        let _ = std::fs::remove_dir_all(root);
        assert_eq!(view["defaults"]["visual_tool"]["model"], "m");
        let encoded = view.to_string();
        for private in [
            "private.example",
            "secret-value",
            "PRIVATE_ENV",
            "private-response",
            "upstream-m",
        ] {
            assert!(!encoded.contains(private));
        }
        config.providers.get_mut("route").unwrap().model_map.clear();
        assert!(
            catalog_view(&config)["models"]
                .as_array()
                .unwrap()
                .is_empty()
        );
    }
    #[test]
    fn plugin_model_whitelist_roundtrips_all_agent_protocols() {
        let root = std::env::temp_dir().join(crate::media::visual_artifacts::new_id());
        let path = root.join("providers.yml");
        let allowed = json!([
            {"provider":"deepseek","model":"deepseek-flash"},
            {"provider":"responses","model":"gpt-6.2-sol"},
            {"provider":"local","model":"local-chat"}
        ]);
        let mut payload = json!({
            "revision":disk_revision(&path).unwrap(),
            "providers":[
                {"id":"deepseek","url":"https://m.example/v1","api_type":"anthropic-messages","models":["deepseek-flash","deepseek-other"]},
                {"id":"responses","url":"https://r.example/v1","api_type":"openai-responses","models":["gpt-6.2-sol"]},
                {"id":"local","url":"http://localhost:1/v1","api_type":"openai-completions","models":["local-chat"]}
            ],
            "orchestrator_provider":"local","orchestrator_model":"local-chat",
            "plugin_models":{"web":allowed}
        });
        save_settings(&path, serde_json::from_value(payload.clone()).unwrap())
            .unwrap()
            .unwrap();
        let loaded = load_config(&path).unwrap();
        assert_eq!(json!(loaded.plugin_models["web"]), allowed);
        let catalog = plugin_catalog_view(&loaded, "web");
        let actual = catalog["models"].as_array().unwrap().iter()
            .map(|m| (m["provider"].as_str().unwrap(), m["id"].as_str().unwrap(), m["api_type"].as_str().unwrap()))
            .collect::<Vec<_>>();
        assert_eq!(actual, [
            ("deepseek", "deepseek-flash", "anthropic-messages"),
            ("local", "local-chat", "openai-completions"),
            ("responses", "gpt-6.2-sol", "openai-responses"),
        ]);
        assert_eq!(catalog["defaults"]["agent"]["model"], "local-chat");

        // A default-only save must keep previously approved plugin models intact.
        payload.as_object_mut().unwrap().remove("plugin_models");
        payload["revision"] = json!(disk_revision(&path).unwrap());
        payload["orchestrator_provider"] = json!("responses");
        payload["orchestrator_model"] = json!("gpt-6.2-sol");
        save_settings(&path, serde_json::from_value(payload).unwrap())
            .unwrap()
            .unwrap();
        let loaded = load_config(&path).unwrap();
        assert_eq!(json!(loaded.plugin_models["web"]), allowed);
        assert_eq!(loaded.orchestrator_model.as_deref(), Some("gpt-6.2-sol"));
        let _ = std::fs::remove_dir_all(root);
    }


    /// A pick on a Responses or Messages provider must become the saved default:
    /// that is the same route the agent already runs a chat on. Refusing the save
    /// left the next chat on whatever model had been stored before the pick, which
    /// is exactly the "new chat still opens on the old model" a reader complains of.
    #[test]
    fn the_default_route_accepts_every_protocol_the_agent_speaks() {
        let root = std::env::temp_dir().join(crate::media::visual_artifacts::new_id());
        let path = root.join("providers.yml");
        write_yaml_atomic(&path, &json!([
            {"id":"llm-pi-ai","config":{"providers":{
                "completions":{"baseURL":"https://c.example/v1","api":"openai-completions","models":[{"id":"c-model"}]},
                "responses":{"baseURL":"https://r.example/v1","api":"openai-responses","models":[{"id":"r-model"}]},
                "messages":{"baseURL":"https://m.example/v1","api":"anthropic-messages","models":[{"id":"m-model"}]}
            }}},
            {"id":"agent-default-model","config":{"provider":"completions","model":"c-model"}}
        ])).unwrap();
        for (provider, model) in [("responses", "r-model"), ("messages", "m-model")] {
            let view = settings_view(&load_config(&path).unwrap(), disk_revision(&path).unwrap());
            let edit = json!({"revision":view["revision"],"providers":view["providers"],
                "orchestrator_provider":provider,"orchestrator_model":model});
            save_settings(&path, serde_json::from_value(edit).unwrap())
                .unwrap()
                .unwrap();
            let saved = load_config(&path).unwrap();
            assert_eq!(saved.orchestrator_provider.as_deref(), Some(provider));
            assert_eq!(saved.orchestrator_model.as_deref(), Some(model));
            assert!(
                agent_api(&saved.providers[provider].api_type),
                "the saved default is a route the agent can run: {provider}"
            );
        }
        assert!(!agent_api("some-other-protocol"));
        let _ = std::fs::remove_dir_all(root);
    }

    /// An ordinary setup — the conversation on a Responses or Messages route, the
    /// dedicated vision route on the Responses provider — must save, and the saved
    /// default must be the one the next chat opens on. Both were once refused, and
    /// every refusal silently left the next chat on the model stored before it.
    #[test]
    fn a_responses_conversation_with_a_responses_vision_route_saves_and_takes_effect() {
        let root = std::env::temp_dir().join(crate::media::visual_artifacts::new_id());
        let path = root.join("providers.yml");
        write_yaml_atomic(&path, &json!([
            {"id":"llm-pi-ai","config":{"providers":{
                "c":{"baseURL":"https://c.example/v1","api":"openai-completions","models":[{"id":"c-model"}]},
                "r":{"baseURL":"https://r.example/v1","api":"openai-responses","models":[{"id":"r-model"}]},
                "m":{"baseURL":"https://m.example/v1","api":"anthropic-messages","models":[{"id":"m-model"}]}
            }}},
            {"id":"agent-default-model","config":{"provider":"c","model":"c-model"}}
        ])).unwrap();
        write_yaml_atomic(
            &generation_settings_path(&path),
            &json!({"visual_tool":{"provider":"r","model":"r-model","reasoning_effort":"medium"}}),
        )
        .unwrap();
        let view = settings_view(&load_config(&path).unwrap(), disk_revision(&path).unwrap());
        let edit = json!({"revision":view["revision"],"providers":view["providers"],
            "orchestrator_provider":"r","orchestrator_model":"r-model"});
        save_settings(&path, serde_json::from_value(edit).unwrap())
            .unwrap()
            .unwrap();
        let saved = load_config(&path).unwrap();
        assert_eq!(saved.orchestrator_provider.as_deref(), Some("r"));
        assert_eq!(saved.visual_tool.provider.as_deref(), Some("r"));
        // The pick reaches the state a new chat is built from, not just the file.
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let mut state = crate::server::agent_service::tests::test_state(
            &root,
            listener.local_addr().unwrap(),
        );
        apply_agent_config(&mut state, &saved);
        assert_eq!(state.default_model, "r-model");
        assert_eq!(state.provider_name, "r");
        assert!(state.provider_routes["r"].responses);
        // Image generation is the one caller that needs an OpenAI image endpoint.
        let view = settings_view(&saved, disk_revision(&path).unwrap());
        let edit = json!({"revision":view["revision"],"providers":view["providers"],
            "image_generation":{"provider":"m","model":"m-model"}});
        assert!(save_settings(&path, serde_json::from_value(edit).unwrap())
            .unwrap_err()
            .to_string()
            .contains("image_generation provider is incompatible"));
        // Dedicated image models like gpt-image-2 do not live in the chat model
        // catalog and must not block switching the main default model.
        let img_edit = json!({"revision":view["revision"],"providers":view["providers"],
            "orchestrator_provider":"c","orchestrator_model":"c-model",
            "image_generation":{"provider":"r","model":"gpt-image-2"}});
        let (with_img, _) = save_settings(&path, serde_json::from_value(img_edit).unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(with_img.image_generation.model.as_deref(), Some("gpt-image-2"));
        let view2 = settings_view(&with_img, disk_revision(&path).unwrap());
        let switch_main = json!({"revision":view2["revision"],"providers":view2["providers"],
            "orchestrator_provider":"r","orchestrator_model":"r-model"});
        let (switched, _) = save_settings(&path, serde_json::from_value(switch_main).unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(switched.orchestrator_provider.as_deref(), Some("r"));
        assert_eq!(switched.orchestrator_model.as_deref(), Some("r-model"));
        assert_eq!(switched.image_generation.model.as_deref(), Some("gpt-image-2"));
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn built_in_presets_populate_efforts_and_context_limits_and_allow_overrides() {
        let root = std::env::temp_dir().join(crate::media::visual_artifacts::new_id());
        let path = root.join("providers.yml");
        write_yaml_atomic(&path, &json!([
            {"id":"llm-pi-ai","config":{"providers":{
                "gpt-proxy":{"baseURL":"http://127.0.0.1:58081/v1","api":"openai-completions","models":[
                    {"id":"gpt-6-luna"},
                    {"id":"gpt-6.1-terra"},
                    {"id":"gpt-6.2-astra"},
                    {"id":"gpt-6.2-sol"}
                ]},
                "deepseek":{"baseURL":"https://api.deepseek.com/v1","api":"openai-completions","models":[
                    {"id":"deepseek-flash"},
                    {"id":"deepseek-v4-pro"}
                ]},
                "moonshot":{"baseURL":"https://api.moonshot.cn/v1","api":"openai-completions","models":[
                    {"id":"kimi-k2.6"},
                    {"id":"kimi-k3"}
                ]}
            }}},
            {"id":"agent-default-model","config":{"provider":"gpt-proxy","model":"gpt-6.2-sol"}}
        ])).unwrap();
        // Simulate stale empty capability records saved before presets existed.
        write_yaml_atomic(
            &generation_settings_path(&path),
            &json!({"model_capabilities":{"gpt-proxy":{"gpt-6.2-sol":{"reasoning_efforts":[],"default_effort":null,"fast_mode":false}}}}),
        )
        .unwrap();

        let loaded = load_config(&path).unwrap();
        let sol = &loaded.model_capabilities["gpt-proxy"]["gpt-6.2-sol"];
        assert_eq!(sol.reasoning_efforts, vec!["low", "medium", "high", "xhigh", "max"]);
        assert_eq!(sol.default_effort.as_deref(), Some("medium"));
        assert!(sol.fast_mode);
        assert_eq!(sol.context_window, Some(1_050_000));
        assert_eq!(sol.max_output_tokens, Some(128_000));

        let terra = &loaded.model_capabilities["gpt-proxy"]["gpt-6.1-terra"];
        assert_eq!(terra.reasoning_efforts, vec!["none", "low", "medium", "high", "xhigh", "max"]);
        assert_eq!(terra.default_effort.as_deref(), Some("medium"));
        assert!(terra.fast_mode);

        let k26 = &loaded.model_capabilities["moonshot"]["kimi-k2.6"];
        assert!(k26.reasoning_efforts.is_empty());
        assert_eq!(k26.context_window, Some(262_144));
        assert_eq!(k26.max_output_tokens, Some(65_536));

        let k3 = &loaded.model_capabilities["moonshot"]["kimi-k3"];
        assert_eq!(k3.reasoning_efforts, vec!["low", "high", "max"]);
        assert_eq!(k3.default_effort.as_deref(), Some("max"));
        assert_eq!(k3.context_window, Some(1_048_576));
        assert_eq!(k3.max_output_tokens, Some(131_072));

        let mut state = crate::server::agent_service::tests::test_state(&root, "127.0.0.1:1".parse().unwrap());
        apply_agent_config(&mut state, &loaded);
        assert_eq!(crate::model::model_settings::context_window(&state, "gpt-6.2-sol"), 1_050_000);
        assert_eq!(
            crate::model::model_settings::output_tokens(&state, "gpt-6.2-sol", 1_000_000, 1_000),
            128_000
        );
        state.provider_name = "deepseek".into();
        assert_eq!(crate::model::model_settings::context_window(&state, "deepseek-flash"), 1_048_576);
        assert_eq!(
            crate::model::model_settings::output_tokens(&state, "deepseek-flash", 1_024_000, 1_000),
            393_216
        );

        // User-edited context_window & max_output_tokens persist into providers.yml and win over presets.
        let mut view = settings_view(&loaded, disk_revision(&path).unwrap());
        assert_eq!(view["model_presets"]["models"]["gpt-6.2-sol"]["context_window"], 1_050_000);
        assert!(view["model_presets"]["vendors"].as_array().unwrap().len() >= 6);
        let providers = view["providers"].as_array_mut().unwrap();
        let gpt = providers.iter_mut().find(|p| p["id"] == "gpt-proxy").unwrap();
        gpt["model_capabilities"]["gpt-6.2-sol"]["context_window"] = json!(500_000);
        gpt["model_capabilities"]["gpt-6.2-sol"]["max_output_tokens"] = json!(64_000);
        let edit = json!({
            "revision": view["revision"],
            "providers": view["providers"],
            "orchestrator_provider": "gpt-proxy",
            "orchestrator_model": "gpt-6.2-sol"
        });
        let (saved, _) = save_settings(&path, serde_json::from_value(edit).unwrap())
            .unwrap()
            .unwrap();
        assert_eq!(saved.model_capabilities["gpt-proxy"]["gpt-6.2-sol"].context_window, Some(500_000));
        assert_eq!(saved.model_capabilities["gpt-proxy"]["gpt-6.2-sol"].max_output_tokens, Some(64_000));
        let reloaded = load_config(&path).unwrap();
        assert_eq!(reloaded.model_capabilities["gpt-proxy"]["gpt-6.2-sol"].context_window, Some(500_000));
        assert_eq!(reloaded.model_capabilities["gpt-proxy"]["gpt-6.2-sol"].max_output_tokens, Some(64_000));
        let _ = std::fs::remove_dir_all(root);
    }

    #[tokio::test]
    async fn direct_studio_passthrough_lists_and_executes_model3d_with_live_sync() {
        let root = std::env::temp_dir().join(format!(
            "direct-studio-passthrough-{}",
            crate::media::visual_artifacts::new_id()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let cfg_path = root.join("providers.yml");
        write_yaml_atomic(
            &cfg_path,
            &json!([
                {"id":"llm-pi-ai","config":{"providers":{
                    "local":{"baseURL":"http://127.0.0.1:1/v1","api":"openai-completions","models":[{"id":"dummy"}]}
                }}},
                {"id":"agent-default-model","config":{"provider":"local","model":"dummy"}}
            ]),
        )
        .unwrap();

        let ws = Arc::new(crate::tools::Workspace::new(&root).unwrap());
        let services = AgentServices::start(&cfg_path, ws, false).await.unwrap();
        let state = services.proxy.clone();

        // 1. Listing design tools returns full schemas including Mini-Blender tools.
        let resp = list_direct_studio_tools(
            axum::extract::State(state.clone()),
            HeaderMap::new(),
            axum::extract::Query(StudioToolsListQuery {
                plugin: Some("design".into()),
                tool: Some("design__model3d".into()),
                compact: Some(false),
            }),
        )
        .await;
        assert_eq!(resp.status(), StatusCode::OK);
        let bytes = axum::body::to_bytes(resp.into_body(), 1024 * 1024).await.unwrap();
        let listed: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(listed["count"], 5);
        let names: Vec<&str> = listed["tools"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|t| t["name"].as_str())
            .collect();
        assert!(names.contains(&"design__model3d_init"));
        assert!(names.contains(&"design__model3d_add"));
        assert!(names.contains(&"design__model3d_export_obj"));
        assert!(listed["tools"][0]["inputSchema"].is_object());

        // 2. Non-studio plugins are rejected.
        let bad_plugin = list_direct_studio_tools(
            axum::extract::State(state.clone()),
            HeaderMap::new(),
            axum::extract::Query(StudioToolsListQuery {
                plugin: Some("ssh".into()),
                tool: None,
                compact: None,
            }),
        )
        .await;
        assert_eq!(bad_plugin.status(), StatusCode::BAD_REQUEST);

        let bad_tool = call_direct_studio_tool(
            axum::extract::State(state.clone()),
            HeaderMap::new(),
            Json(StudioToolCallRequest {
                tool: "ssh__exec".into(),
                arguments: json!({}),
                workspace: None,
            }),
        )
        .await;
        assert!(matches!(
            bad_tool.status(),
            StatusCode::FORBIDDEN | StatusCode::NOT_FOUND
        ));

        // 3. Cross-site browser requests are blocked.
        let mut cross_headers = HeaderMap::new();
        cross_headers.insert("sec-fetch-site", "cross-site".parse().unwrap());
        let cross_resp = call_direct_studio_tool(
            axum::extract::State(state.clone()),
            cross_headers,
            Json(StudioToolCallRequest {
                tool: "design__model3d_init".into(),
                arguments: json!({"path": "blocked.qdesign"}),
                workspace: None,
            }),
        )
        .await;
        assert_eq!(cross_resp.status(), StatusCode::FORBIDDEN);

        // 4. Executing design__model3d_init + design__model3d_add works with explicit workspace
        //    AND pushes live doc_updated events onto the design studio-action bus.
        let custom_ws = root.join("art_ws");
        std::fs::create_dir_all(&custom_ws).unwrap();
        let custom_ws_str = crate::tools::file_edit::display_path(&custom_ws);
        let (base_seq, _) = poll_studio_actions("design", 0);

        let init_resp = call_direct_studio_tool(
            axum::extract::State(state.clone()),
            HeaderMap::new(),
            Json(StudioToolCallRequest {
                tool: "design__model3d_init".into(),
                arguments: json!({
                    "path": "bust_direct.qdesign",
                    "width": 320,
                    "height": 400,
                    "note": "MCP direct init"
                }),
                workspace: Some(custom_ws_str.clone()),
            }),
        )
        .await;
        assert_eq!(init_resp.status(), StatusCode::OK);
        let init_body: Value = serde_json::from_slice(
            &axum::body::to_bytes(init_resp.into_body(), 1024 * 1024)
                .await
                .unwrap(),
        )
        .unwrap();
        assert_eq!(init_body["ok"], true);
        assert_eq!(init_body["plugin"], "design");
        assert!(custom_ws.join("bust_direct.qdesign").exists());

        let add_resp = call_direct_studio_tool(
            axum::extract::State(state.clone()),
            HeaderMap::new(),
            Json(StudioToolCallRequest {
                tool: "design__model3d_add".into(),
                arguments: json!({
                    "path": "bust_direct.qdesign",
                    "id": "head_block",
                    "primitive": "cube",
                    "scale": [0.8, 1.0, 0.85],
                    "note": "Add head block directly from MCP"
                }),
                workspace: Some(custom_ws_str),
            }),
        )
        .await;
        assert_eq!(add_resp.status(), StatusCode::OK);
        let add_body: Value = serde_json::from_slice(
            &axum::body::to_bytes(add_resp.into_body(), 1024 * 1024)
                .await
                .unwrap(),
        )
        .unwrap();
        assert_eq!(add_body["ok"], true);

        let (seq_after, actions) = poll_studio_actions("design", base_seq);
        assert!(seq_after > base_seq);
        assert!(
            actions
                .iter()
                .any(|a| a["action"] == "doc_updated" && a["params"]["tool"] == "design__model3d_add"),
            "expected live doc_updated studio action for design__model3d_add, got {actions:?}"
        );

        services.shutdown();
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn official_vendor_relay_resolves_specs_family_inheritance_and_cost_multiplier() {
        let root = std::env::temp_dir().join(format!(
            "vendor-relay-specs-{}",
            crate::media::visual_artifacts::new_id()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("providers.yml");
        let rev = disk_revision(&path).unwrap();
        let edit = json!({
            "revision": rev,
            "providers": [
                {
                    "id": "openai",
                    "display_name": "OpenAI (中转)",
                    "preset_vendor": "openai",
                    "url": "https://my-relay.example.com/v1",
                    "api_type": "openai-responses",
                    "cost_multiplier": 0.5,
                    "models": ["gpt-6.3-astra", "gpt-6.4-astra"]
                },
                {
                    "id": "my-local",
                    "display_name": "私有部署",
                    "preset_vendor": "custom",
                    "url": "http://127.0.0.1:11434/v1",
                    "api_type": "openai-completions",
                    "models": ["custom-local-model"]
                }
            ],
            "orchestrator_provider": "openai",
            "orchestrator_model": "gpt-6.3-astra"
        });
        let (saved, saved_rev) = save_settings(&path, serde_json::from_value(edit).unwrap())
            .unwrap()
            .unwrap();
        let view = settings_view(&saved, saved_rev);
        let providers = view["providers"].as_array().unwrap();
        let openai = providers.iter().find(|p| p["id"] == "openai").unwrap();
        assert_eq!(openai["preset_vendor"], "openai");
        assert_eq!(openai["is_relay"], true);
        assert_eq!(openai["official_base_url"], "https://api.openai.com/v1");
        assert_eq!(openai["cost_multiplier"], 0.5);
        // Exact match (gpt-6.3-astra) and unseen future sibling (gpt-6.4-astra) both get official specs + scaled cost.
        assert_eq!(openai["model_spec_sources"]["gpt-6.3-astra"], "official");
        assert_eq!(openai["model_spec_sources"]["gpt-6.4-astra"], "official-family");
        assert_eq!(openai["model_costs"]["gpt-6.3-astra"]["input"], 4.0);
        assert_eq!(openai["model_costs"]["gpt-6.3-astra"]["output"], 20.0);
        assert_eq!(openai["model_costs"]["gpt-6.3-astra"]["cacheRead"], 0.2);
        assert_eq!(openai["model_costs"]["gpt-6.4-astra"]["input"], 4.0);
        assert_eq!(
            openai["model_capabilities"]["gpt-6.4-astra"]["context_window"],
            1_050_000
        );
        assert_eq!(
            openai["model_capabilities"]["gpt-6.4-astra"]["reasoning_efforts"],
            json!(["low", "medium", "high", "xhigh", "max"])
        );

        let local = providers.iter().find(|p| p["id"] == "my-local").unwrap();
        assert!(local["preset_vendor"].is_null());
        assert_eq!(local["is_relay"], false);
        assert!(local["model_costs"].as_object().unwrap().is_empty());

        // Reload from disk and verify persistence + runtime route costs.
        let reloaded = load_config(&path).unwrap();
        let mut agent_state = crate::server::agent_service::tests::test_state(
            &root,
            "127.0.0.1:1".parse().unwrap(),
        );
        apply_agent_config(&mut agent_state, &reloaded);
        let route = &agent_state.provider_routes["openai"];
        assert_eq!(route.model_costs["gpt-6.3-astra"].input, 4.0);
        assert_eq!(route.model_costs["gpt-6.4-astra"].output, 20.0);
        assert_eq!(route.context_windows["gpt-6.4-astra"], 1_050_000);

        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn new_relay_reuses_agent_saved_same_vendor_official_pricing_and_gemini_route() {
        let root = std::env::temp_dir().join(format!(
            "qa-vendor-shared-pricing-{}",
            crate::media::visual_artifacts::new_id()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("providers.yml");
        std::fs::write(
            &path,
            serde_yaml::to_string(&json!([{
                "id": "llm-pi-ai",
                "config": {
                    "providers": {
                        "deepseek": {
                            "baseURL": "https://api.deepseek.com/anthropic",
                            "apiKey": "sk-ds-official",
                            "api": "anthropic-messages",
                            "presetVendor": "deepseek",
                            "models": [{
                                "id": "deepseek-custom-v4",
                                "contextWindow": 524288,
                                "maxTokens": 131072,
                                "reasoningEfforts": {"low": {}, "high": {}},
                                "cost": {
                                    "input": 1.5,
                                    "output": 6.0,
                                    "cacheRead": 0.05,
                                    "currency": "CNY"
                                }
                            }]
                        }
                    }
                }
            }]))
            .unwrap(),
        )
        .unwrap();

        let rev = disk_revision(&path).unwrap();
        let edit = json!({
            "revision": rev,
            "providers": [
                {
                    "id": "deepseek",
                    "display_name": "DeepSeek",
                    "url": "https://api.deepseek.com/anthropic",
                    "api_type": "anthropic-messages",
                    "preset_vendor": "deepseek",
                    "models": ["deepseek-custom-v4"]
                },
                {
                    "id": "deepseek-relay",
                    "display_name": "DeepSeek 中转站",
                    "url": "https://relay.example.com/anthropic",
                    "api_type": "anthropic-messages",
                    "preset_vendor": "deepseek",
                    "api_key": "sk-relay",
                    "models": ["deepseek-custom-v4"]
                },
                {
                    "id": "google",
                    "display_name": "Google Gemini",
                    "url": "https://generativelanguage.googleapis.com/v1beta",
                    "api_type": "google-gemini",
                    "preset_vendor": "google",
                    "api_key": "AIza-test",
                    "models": ["gemini-3.1-pro"]
                }
            ],
            "orchestrator_provider": "deepseek-relay",
            "orchestrator_model": "deepseek-custom-v4"
        });

        let (saved, saved_rev) = save_settings(&path, serde_json::from_value(edit).unwrap())
            .unwrap()
            .unwrap();
        let view = settings_view(&saved, saved_rev);
        let providers = view["providers"].as_array().unwrap();

        let relay = providers.iter().find(|p| p["id"] == "deepseek-relay").unwrap();
        assert_eq!(relay["preset_vendor"], "deepseek");
        assert_eq!(relay["is_relay"], true);
        assert_eq!(relay["model_spec_sources"]["deepseek-custom-v4"], "vendor-shared");
        assert_eq!(relay["model_costs"]["deepseek-custom-v4"]["input"], 1.5);
        assert_eq!(relay["model_costs"]["deepseek-custom-v4"]["output"], 6.0);
        assert_eq!(relay["model_costs"]["deepseek-custom-v4"]["currency"], "CNY");
        assert_eq!(
            relay["model_capabilities"]["deepseek-custom-v4"]["context_window"],
            524288
        );

        let gemini = providers.iter().find(|p| p["id"] == "google").unwrap();
        assert_eq!(gemini["api_type"], "google-gemini");
        assert_eq!(gemini["is_relay"], false);
        assert_eq!(gemini["model_costs"]["gemini-3.1-pro"]["input"], 2.0);

        let mut agent_state = crate::server::agent_service::tests::test_state(
            &root,
            "127.0.0.1:1".parse().unwrap(),
        );
        apply_agent_config(&mut agent_state, &saved);
        let relay_route = &agent_state.provider_routes["deepseek-relay"];
        assert!(relay_route.messages);
        assert!(!relay_route.gemini);
        assert_eq!(relay_route.model_costs["deepseek-custom-v4"].input, 1.5);

        let gemini_route = &agent_state.provider_routes["google"];
        assert!(gemini_route.gemini);
        assert!(!gemini_route.messages);
        assert!(!gemini_route.responses);
        assert_eq!(gemini_route.model_costs["gemini-3.1-pro"].input, 2.0);

        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn incompatible_efforts_and_fast_mode_auto_heal_instead_of_blocking_settings_save() {
        let root = std::env::temp_dir().join(crate::media::visual_artifacts::new_id());
        let path = root.join("providers.yml");
        write_yaml_atomic(&path, &json!([
            {"id":"llm-pi-ai","config":{"providers":{
                "ds":{"baseURL":"https://api.deepseek.com/anthropic","api":"anthropic-messages","presetVendor":"deepseek","models":[{"id":"deepseek-flash"}]}
            }}},
            {"id":"agent-default-model","config":{"provider":"ds","model":"deepseek-flash"}}
        ])).unwrap();
        let rev = disk_revision(&path).unwrap();
        let edit = json!({
            "revision": rev,
            "providers": [
                {
                    "id": "ds",
                    "display_name": "DeepSeek",
                    "url": "https://api.deepseek.com/anthropic",
                    "api_type": "anthropic-messages",
                    "preset_vendor": "deepseek",
                    "models": ["deepseek-flash"],
                    "model_capabilities": {
                        "deepseek-flash": {
                            "reasoning_efforts": ["low", "high", "max"],
                            "default_effort": "medium",
                            "fast_mode": false
                        }
                    }
                }
            ],
            "orchestrator_provider": "ds",
            "orchestrator_model": "deepseek-flash",
            "reasoning_effort": "medium",
            "fast_mode": true,
            "blueprint_archivist": {
                "provider": "ds",
                "model": "deepseek-flash",
                "reasoning_effort": "medium"
            },
            "visual_tool": {
                "provider": "ds",
                "model": "deepseek-flash",
                "reasoning_effort": "none"
            }
        });
        let (saved, _) = save_settings(&path, serde_json::from_value(edit).unwrap())
            .expect("settings save must auto-heal incompatible efforts instead of returning 400")
            .expect("revision should match");
        assert_eq!(saved.blueprint_archivist.reasoning_effort, None);
        assert_eq!(saved.visual_tool.reasoning_effort, None);
        assert!(
            saved
                .reasoning_effort
                .as_deref()
                .is_none_or(|e| ["low", "high", "max"].contains(&e)),
            "orchestrator effort should fall back to a supported level or None: {:?}",
            saved.reasoning_effort
        );
        assert!(!saved.fast_mode);
        let cap = &saved.model_capabilities["ds"]["deepseek-flash"];
        assert!(
            cap.default_effort
                .as_deref()
                .is_none_or(|e| cap.reasoning_efforts.iter().any(|x| x == e))
        );
        let _ = std::fs::remove_dir_all(root);
    }

    #[test]
    fn hermitcrab_teacher_persists_keyless_local_route_and_respects_off_mode() {
        let dir = tempfile::TempDir::new().unwrap();
        let path = dir.path().join("config.yaml");
        let mut payload = json!({
            "revision": disk_revision(&path).unwrap(),
            "providers": [{
                "id": "local-201",
                "url": "http://10.10.10.201:12891/v1",
                "api_type": "openai-completions",
                "models": ["qwen4-35b-a3b"]
            }],
            "orchestrator_provider": "local-201",
            "orchestrator_model": "qwen4-35b-a3b",
            "hermitcrab_teacher": {
                "provider": "local-201",
                "model": "qwen4-35b-a3b"
            },
            "hermitcrab_teacher_mode": "ask_when_uncertain"
        });
        let (saved, _) = save_settings(&path, serde_json::from_value(payload.clone()).unwrap())
            .unwrap()
            .expect("save hermitcrab teacher settings");
        assert_eq!(saved.hermitcrab_teacher.provider.as_deref(), Some("local-201"));
        assert_eq!(saved.hermitcrab_teacher.model.as_deref(), Some("qwen4-35b-a3b"));
        assert_eq!(saved.hermitcrab_teacher_mode, "ask_when_uncertain");

        let route = super::config::resolve_hermitcrab_teacher_route(&saved)
            .expect("keyless local 201 route should resolve");
        assert_eq!(route.url, "http://10.10.10.201:12891/v1");
        assert_eq!(route.model, "qwen4-35b-a3b");
        assert_eq!(route.api_key, None);
        assert_eq!(route.mode, "ask_when_uncertain");

        payload["revision"] = json!(disk_revision(&path).unwrap());
        payload["hermitcrab_teacher_mode"] = json!("off");
        let (off_cfg, _) = save_settings(&path, serde_json::from_value(payload).unwrap())
            .unwrap()
            .expect("disable hermitcrab teacher");
        assert_eq!(super::config::resolve_hermitcrab_teacher_route(&off_cfg), None);
    }
