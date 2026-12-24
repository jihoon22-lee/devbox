//! Each launch of a task gets the next scope number. The resumes run with scopes on against the
//! owned fake `tmux`, so no scope is started: the scripts say which would be.
use super::*;

impl Ended {
    async fn scoped() -> Self {
        let mut f = Self::new("claude", Some("claude-session")).await;
        Arc::get_mut(&mut f.svc).expect("owned service").use_scope = true;
        f
    }
    fn assert_scope(&self, script: &str, generation: u32) {
        let unit = devbox_core::agent_scope::AgentScope::unit(
            self.svc.paths.instance.as_str(),
            "a",
            generation,
        );
        assert!(script.contains(&format!("--unit '{unit}' -- ")), "{script}");
    }
    /// The current launch's tool ends and its terminal goes away.
    async fn end(&self) {
        let launch = self.binding().await.launch_id.expect("launch");
        let phase = self.svc.phase_path(&self.task().await, &launch);
        fs::write(phase, "exit:0\n").expect("the tool ended");
        self.close().await;
    }
}

#[test]
fn resume_numbers_the_next_scope() {
    with_fake_tmux("scope_numbers::resume_numbers_the_next_scope", || async {
        // A new task's first launch. The fake `tmux` runs no pane, so no scope is started.
        let f = Ended::scoped().await;
        let folder = f.root.path().join("project");
        let git = |args: &[&str]| {
            let done = std::process::Command::new("git")
                .args([
                    "-c",
                    "user.name=fixture",
                    "-c",
                    "user.email=fixture@example.invalid",
                ])
                .args(["-c", "commit.gpgSign=false"])
                .args(args)
                .current_dir(&folder)
                .status()
                .expect("git");
            assert!(done.success());
        };
        git(&["init", "-b", "main"]);
        git(&["commit", "--allow-empty", "-m", "fixture"]);
        let created = f
            .svc
            .create(crate::model::CreateAgentTask {
                project_id: "p".into(),
                title: "owned".into(),
                profile: "claude".into(),
                base_branch: None,
                worktree: false,
                prompt: String::new(),
                branch: None,
            })
            .await
            .expect("new task");
        let first = f.svc.launch_binding(&created.id).await.expect("binding");
        assert_eq!(first.generation, 1);
        f.svc.shutdown().await;
        let script = f.svc.paths.data_dir.join("agents").join(&created.id);
        let script = fs::read_to_string(script.join("start.sh")).expect("start script");
        let unit = devbox_core::agent_scope::AgentScope::unit(
            f.svc.paths.instance.as_str(),
            &created.id,
            1,
        );
        assert!(script.contains(&format!("--unit '{unit}' -- ")), "{script}");

        // A binding stored by 1.0.x has no number.
        let f = Ended::scoped().await;
        f.svc
            .db
            .write(|tx| {
                tx.execute(
                    "UPDATE agents_runtime SET body=json_remove(body,'$.generation') WHERE id='a'",
                    [],
                )
            })
            .await
            .expect("old body");
        assert_eq!(f.binding().await.generation, 0);
        f.svc.resume("a").await.expect("resume");
        f.assert_scope(&f.script().await, 1);
        f.end().await;
        f.svc.resume("a").await.expect("resume again");
        f.assert_scope(&f.script().await, 2);
        f.end().await;

        // A resume that fails restores the launch and keeps the number it used.
        let f = Ended::scoped().await;
        f.svc.resume("a").await.expect("resume");
        f.end().await;
        let before = f.binding().await;
        fail_tmux(Some("new-session"));
        f.svc.resume("a").await.expect_err("no terminal");
        fail_tmux(None);
        let restored = f.binding().await;
        assert_eq!(restored.launch_id, before.launch_id);
        assert_eq!(restored.generation, 2);
        f.svc.resume("a").await.expect("resume after the failure");
        f.assert_scope(&f.script().await, 3);
        f.close().await;
    });
}
