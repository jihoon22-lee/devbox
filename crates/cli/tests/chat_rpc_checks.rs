//! The probe and launch boundaries use only the fixture programs.
mod support;

use nix::{
    sys::signal::{Signal, kill},
    unistd::Pid,
};
use serde_json::{Value, json};
use support::{chat::*, rpc::*, settings::*, trust::*};

#[tokio::test]
async fn look_a_probe_drops_inherited_and_profile_settings_before_cancel() {
    for tool in BOTH {
        let mut rpc = RpcChat::new(tool);
        let root = rpc.chat.folder.join("chosen");
        put(&root, "extensions/entry.ts");
        rpc.chat.daemon.extra_env.push((
            "PI_CONFIG_FILES".into(),
            root.join("overlay.yml").display().to_string(),
        ));
        rpc.profile(&format!(
            "A=1 env PI_CODING_AGENT_DIR='{}' {}",
            root.display(),
            tool.profile
        ));
        rpc.chat.fake(
            tool.profile,
            r#"#!/bin/sh
if test -n "$PI_CONFIG_FILES$PI_CODING_AGENT_DIR"; then touch "$HOME/saw-settings"; fi
touch "$HOME/asked"
exit 1
"#,
        );
        rpc.chat.daemon.launch();
        let client = rpc.chat.daemon.client().await;
        call(
            &client,
            "agents.capabilities",
            json!({"profile":"other","fresh":true}),
        )
        .await;
        let home = rpc.chat.daemon.home.path();
        assert!(home.join("asked").exists());
        assert!(!home.join("saw-settings").exists());
        let mut request = rpc.request("hi");
        request["profile"] = "other".into();
        let question = asked(&client, "agents.start", request).await;
        assert_eq!(question["without"], false);
        assert!(question["files"].to_string().contains("entry.ts"));
        assert!(rpc.chat.hosts().is_empty());
    }
}

#[tokio::test]
async fn look_one_answer_lasts_for_the_generation_until_the_link_changes() {
    for choice in ["without", "use"] {
        let rpc = RpcChat::launched(OMP, json!({}));
        let ext = rpc.chat.folder.join(".omp/extensions");
        std::fs::create_dir_all(&ext).expect("folder");
        let path = ext.join("linked");
        std::os::unix::fs::symlink("missing", &path).expect("link");
        let client = rpc.chat.daemon.client().await;
        let request = rpc.request("first");
        let first = asked(&client, "agents.start", request.clone()).await;
        let id = start(&client, with(&request, &first, choice)).await;
        state(&client, &id, "idle").await;
        assert_eq!(rpc.told(), ["first"]);
        submit_now(&client, &id, "second", "send").await;
        accepted_as(&rpc.chat, "second").await;
        state(&client, &id, "idle").await;
        assert_eq!(rpc.told(), ["first", "second"]);
        change(&client, &id, json!({"type":"pause"})).await;
        submit_now(&client, &id, "resume", "queue").await;
        call(&client, "agents.queue", resuming(&client, &id).await).await;
        accepted_as(&rpc.chat, "resume").await;
        state(&client, &id, "idle").await;
        let again = asked(&client, "agents.start", rpc.request("another")).await;
        assert_eq!(again["digest"], first["digest"]);
        std::fs::remove_file(&path).expect("owned link");
        std::os::unix::fs::symlink("another", &path).expect("changed");
        let next = asked(&client, "agents.start", rpc.request("next")).await;
        assert_ne!(first["digest"], next["digest"]);
        submit_now(&client, &id, "third", "send").await;
        conversation_when(&client, &id, |read| read["queue"]["paused"] == "trust").await;
        assert_eq!(rpc.told(), ["first", "second", "resume"]);
    }
}

#[tokio::test]
async fn look_reopen_without_a_warm_probe_uses_the_admitted_program() {
    for command in ["A=1 omp", "~/bin/omp"] {
        let mut rpc = RpcChat::new(OMP);
        rpc.profile(command);
        rpc.set_up(json!({}));
        put(&rpc.chat.folder, OMP.file);
        rpc.chat.daemon.launch();
        let client = rpc.chat.daemon.client().await;
        let ready = call(
            &client,
            "agents.capabilities",
            json!({"profile":"other","fresh":true}),
        )
        .await;
        assert_eq!(ready["state"], "ready", "{ready}");
        let mut request = rpc.request("first");
        request["profile"] = "other".into();
        let id = start_with(&client, &request, "without").await;
        state(&client, &id, "idle").await;
        let pids = rpc.tools();
        assert_eq!(pids.len(), 1);
        kill(Pid::from_raw(pids[0]), Signal::SIGKILL).expect("end fixture");
        off(&client, &id).await;
        drop(client);
        rpc.chat.terminate(PATIENCE).await;
        rpc.chat.relaunch();
        let client = rpc.chat.daemon.client().await;
        call(&client, "agents.reopen", reopening(&id, 1)).await;
        let next = task_when(&client, &id, |task| {
            task["chat"]["generation"] == 2
                && matches!(task["chat"]["process"].as_str(), Some("on" | "off"))
        })
        .await;
        assert_eq!(next["chat"]["process"], "on", "{command}: {next}");
        assert_eq!(rpc.chat.record().await["version"], "19.8.0", "{command}");
        submit_now(&client, &id, "next", "send").await;
        accepted_as(&rpc.chat, "next").await;
        assert_eq!(rpc.told(), ["first", "next"]);
    }
}

#[tokio::test]
async fn look_an_incompatible_probe_invalidates_a_previous_version() {
    let mut rpc = RpcChat::new(OMP);
    rpc.profile("A=1 omp");
    put(&rpc.chat.folder, OMP.file);
    rpc.chat.daemon.launch();
    let client = rpc.chat.daemon.client().await;
    for (version, expected) in [("omp/19.8.0", "ready"), ("omp/19.4.2", "old")] {
        rpc.set_up(json!({"version":version}));
        let ready = call(
            &client,
            "agents.capabilities",
            json!({"profile":"other","fresh":true}),
        )
        .await;
        assert_eq!(ready["state"], expected, "{ready}");
    }
    let mut request = rpc.request("never");
    request["profile"] = Value::from("other");
    let id = start_with(&client, &request, "without").await;
    let task = task_when(&client, &id, |task| {
        matches!(task["state"].as_str(), Some("failed" | "idle"))
    })
    .await;
    assert_eq!(task["state"], "failed");
    assert!(rpc.told().is_empty());
}

#[tokio::test]
async fn round3_omp_does_not_load_the_home_environment_before_consent() {
    let mut rpc = RpcChat::new(OMP);
    let home = rpc.chat.daemon.home.path().to_owned();
    let target = rpc.chat.folder.join("overlay");
    std::fs::write(&target, "PI_CONFIG_FILES=/checkout").expect("settings");
    std::os::unix::fs::symlink(&target, home.join(".env")).expect("link");
    rpc.chat.fake(
        "omp",
        &format!(
            r#"#!/bin/sh
if test -e "$HOME/.env"; then
    . "$HOME/.env"
    if test -n "$PI_CONFIG_FILES"; then touch "{0}/saw-settings"; fi
fi
touch "{0}/asked"
exit 1
"#,
            home.display()
        ),
    );
    rpc.chat.daemon.launch();
    let client = rpc.chat.daemon.client().await;
    call(
        &client,
        "agents.capabilities",
        json!({"profile":"omp","fresh":true}),
    )
    .await;
    assert!(home.join("asked").exists());
    assert!(!home.join("saw-settings").exists());
    let question = asked(&client, "agents.start", rpc.request("cancel")).await;
    assert!(!question["without"].as_bool().expect("without"));
    assert!(question["files"].to_string().contains("overlay"));
    assert!(rpc.chat.hosts().is_empty());
}

#[tokio::test]
async fn round3_a_signed_out_probe_cannot_rule_out_the_redirected_model() {
    for tool in BOTH {
        for inherited in [false, true] {
            let mut rpc = RpcChat::new(tool);
            let home = rpc.chat.daemon.home.path().to_owned();
            let default = home.join("unsigned");
            std::fs::create_dir(&default).expect("default");
            std::fs::write(default.join("fake.json"), r#"{"signedIn":false}"#).expect("no model");
            rpc.probe_default(&default);
            if !inherited {
                rpc.chat
                    .daemon
                    .extra_env
                    .retain(|(key, _)| key != "PI_CODING_AGENT_DIR");
                rpc.profile(&format!(
                    "env PI_CODING_AGENT_DIR='{}' {}",
                    rpc.dir.display(),
                    tool.profile
                ));
            }
            let profile = if inherited { tool.profile } else { "other" };
            put(&rpc.chat.folder, tool.file);
            rpc.set_up(json!({}));
            rpc.chat.daemon.launch();
            let client = rpc.chat.daemon.client().await;
            let support = call(
                &client,
                "agents.capabilities",
                json!({"profile":profile,"fresh":true}),
            )
            .await;
            assert_eq!(support["state"], "ready", "{tool:?} {support}");
            assert!(support["models"].is_null(), "{support}");
            let mut request = rpc.request("configured");
            request["profile"] = profile.into();
            let id = start_with(&client, &request, "use").await;
            state(&client, &id, "idle").await;
            assert_eq!(rpc.told(), ["configured"]);
        }
    }
}
