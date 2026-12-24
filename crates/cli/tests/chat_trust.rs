//! The question before a tool reads the settings files of its folder, with a real daemon, real
//! hosts and the scripted tool, which looks for `.synthetic/{config,rights}.json`.

mod support;

use devbox_cli::client::Client;
use serde_json::{Value, json};
use std::path::{Path, PathBuf};
use support::chat::*;

const CONFIG: &str = ".synthetic/config.json";
const RIGHTS: &str = ".synthetic/rights.json";

/// The scripted tool finds these files, or is told of them.
fn put(folder: &Path, file: &str) {
    let path = folder.join(file);
    std::fs::create_dir_all(path.parent().expect("parent")).expect("folder");
    std::fs::write(path, "{}").expect("file");
}

/// What `method` asks about the folder's settings files.
async fn asked(client: &Client, method: &str, params: Value) -> Value {
    let (code, detail) = refused(client, method, params).await;
    assert_eq!(code, "agents.folder_trust", "{detail}");
    detail
}

/// The same request with an answer to `question`.
fn with(request: &Value, question: &Value, answer: &str) -> Value {
    let mut request = request.clone();
    request["trust"] = json!({"digest":question["digest"],"answer":answer});
    request
}

/// Starts a task whose folder is asked about first.
async fn start_with(client: &Client, request: &Value, answer: &str) -> String {
    let question = asked(client, "agents.start", request.clone()).await;
    start(client, with(request, &question, answer)).await
}

fn choosing(mut request: Value, permission: &str) -> Value {
    request["settings"] = json!({"permission":permission});
    request
}

fn managed() -> Value {
    request(json!({"kind":"managed","projectId":null}), "synth", "hi")
}

fn in_project(project: &str) -> Value {
    request(json!({"kind":"project","projectId":project}), "synth", "hi")
}

/// Tasks, conversations and instructions that are stored, and processes that run.
async fn made(chat: &Chat) -> (usize, usize) {
    let mut stored = 0;
    for table in ["agents_tasks", "agents_chats", "agents_instructions"] {
        stored += chat.query(&format!("SELECT id FROM {table}")).await.len();
    }
    (stored, chat.hosts().len() + chat.tools().len())
}

/// What each tool was opened with, in their order.
fn opens(chat: &Chat) -> Vec<Value> {
    let received = chat.received();
    let opens = received.iter().filter_map(|line| line.get("open"));
    opens.cloned().collect()
}

/// The first line of each tool: its arguments and its folder.
fn starts(chat: &Chat) -> Vec<Value> {
    let mut lines = chat.received();
    lines.retain(|line| line.get("argv").is_some());
    lines
}

/// The stored conversation of `id`.
async fn record(chat: &Chat, id: &str) -> Value {
    let sql = format!("SELECT body FROM agents_chats WHERE id='{id}'");
    serde_json::from_str(&chat.query(&sql).await[0]).expect("record")
}

fn reopening(id: &str, generation: u32) -> Value {
    json!({"id":id,"generation":generation})
}

async fn off(client: &Client, id: &str) -> Value {
    task_when(client, id, |task| task["chat"]["process"] == "off").await
}

async fn on_again(client: &Client, id: &str, generation: u32) {
    task_when(client, id, |task| {
        task["chat"]["generation"] == generation && task["chat"]["process"] == "on"
    })
    .await;
}

/// The tool ends by itself after its first answer.
fn answers_and_leaves() -> Value {
    let actions = vec![accepted(), turn_started(), turn_ended(), json!({"exit":0})];
    on("instruct", actions)
}

fn workdir(task: &Value) -> PathBuf {
    PathBuf::from(task["workdir"].as_str().expect("folder"))
}

#[tokio::test]
async fn nothing_exists_before_the_answer() {
    let chat = Chat::launched();
    let client = chat.daemon.client().await;
    put(&chat.folder, CONFIG);
    std::fs::write(chat.folder.join(".synthetic/note.txt"), "한 문장").expect("note");
    let request = chat.request("hi");
    let question = asked(&client, "agents.start", request.clone()).await;
    assert_eq!(question["folder"], json!(chat.folder));
    assert_eq!(question["files"], json!([CONFIG]));
    assert_eq!(
        (&question["without"], &question["more"]),
        (&json!(true), &json!(0))
    );
    assert_eq!(question["note"], "한 문장");
    assert_eq!(made(&chat).await, (0, 0));

    // Where Devbox makes the folder, that one is not made either.
    let root = &chat.daemon.paths.work_dir;
    put(root, CONFIG);
    let own = managed();
    let of_root = asked(&client, "agents.start", own.clone()).await;
    assert_eq!(
        of_root["folder"],
        json!(root.canonicalize().expect("folder"))
    );
    assert_eq!(made(&chat).await, (0, 0));
    assert_eq!(std::fs::read_dir(root).expect("folder").count(), 1);

    let answered = with(&request, &question, "use");
    let id = start(&client, answered.clone()).await;
    state(&client, &id, "idle").await;
    let open = &opens(&chat)[0];
    assert_eq!(open["trust"], "use");
    assert_eq!(open["shown"], json!([chat.folder.join(CONFIG)]));
    // The answer was lost, and by now the folder has another file.
    put(&chat.folder, RIGHTS);
    assert_eq!(start(&client, answered).await, id);
    assert_eq!(start(&client, request).await, id);
    assert_eq!(chat.query("SELECT id FROM agents_tasks").await.len(), 1);
}

#[tokio::test]
async fn the_first_folder_of_its_own_needs_no_answer() {
    let chat = Chat::launched();
    let client = chat.daemon.client().await;
    let root = &chat.daemon.paths.work_dir;
    assert!(!root.exists());
    let id = start(&client, managed()).await;
    let task = state(&client, &id, "idle").await;
    let real = root.canonicalize().expect("folder");
    assert_eq!(workdir(&task).parent(), Some(real.as_path()));
    assert_eq!(opens(&chat)[0]["trust"], "notAsked");
}

#[tokio::test]
async fn the_answer_is_for_what_was_shown() {
    let chat = Chat::launched();
    let client = chat.daemon.client().await;
    put(&chat.folder, CONFIG);
    let request = chat.request("hi");
    let question = asked(&client, "agents.start", request.clone()).await;
    put(&chat.folder, RIGHTS);
    let late = with(&request, &question, "use");
    let again = asked(&client, "agents.start", late).await;
    assert_eq!(again["files"], json!([CONFIG, RIGHTS]));
    assert_ne!(again["digest"], question["digest"]);
    assert_eq!(made(&chat).await, (0, 0));
    start(&client, with(&request, &again, "use")).await;
}

#[tokio::test]
async fn a_worktree_follows_its_project() {
    let chat = Chat::launched();
    let client = chat.daemon.client().await;
    let project = project(&chat, &client, &[(CONFIG, "{}")]).await;
    let repo = chat.daemon.home.path().join("projects/app");
    let first = start_with(&client, &in_project(&project), "use").await;
    state(&client, &first, "idle").await;

    let id = start(&client, in_worktree(&project)).await;
    let task = state(&client, &id, "idle").await;
    let own = workdir(&task).canonicalize().expect("folder").join(CONFIG);
    let open = opens(&chat).pop().expect("open");
    assert_eq!(open["trust"], "use");
    assert_eq!(open["shown"], json!([own]));

    // Only another branch has this file, so nobody could be asked about it.
    chat.daemon.git(&repo, &["checkout", "-q", "-b", "other"]);
    put(&repo, RIGHTS);
    chat.daemon.git(&repo, &["add", RIGHTS]);
    chat.daemon.git(&repo, &["commit", "-qm", "rights"]);
    chat.daemon.git(&repo, &["checkout", "-q", "-"]);
    let seen = chat.received().len();
    let hosts = chat.hosts().len();
    let mut request = in_worktree(&project);
    request["target"]["baseBranch"] = json!("other");
    let id = start(&client, request).await;
    let task = state(&client, &id, "failed").await;
    assert_eq!(task["reason"], "open_failed");
    let why = json!({"type":"folderFiles","files":[CONFIG, RIGHTS]});
    let failure = record(&chat, &id).await["failure"].clone();
    assert_eq!(failure, json!({"type":"open","why":why}));
    assert_eq!((chat.received().len(), chat.hosts().len()), (seen, hosts));

    let reopen = reopening(&id, 1);
    let question = asked(&client, "agents.reopen", reopen.clone()).await;
    assert_eq!(question["files"], json!([CONFIG, RIGHTS]));
    assert_eq!(get(&client, &id).await["chat"]["generation"], 1);
    let answered = with(&reopen, &question, "use");
    call(&client, "agents.reopen", answered).await;
    on_again(&client, &id, 2).await;
    let open = opens(&chat).pop().expect("open");
    assert_eq!(open["shown"].as_array().expect("files").len(), 2);
}

#[tokio::test]
async fn a_folder_devbox_made_answers_for_itself() {
    let chat = Chat::launched();
    chat.write_script(answers_and_leaves());
    let client = chat.daemon.client().await;
    let mut folders = vec![];
    for _ in 0..2 {
        let id = start(&client, managed()).await;
        off(&client, &id).await;
        let folder = workdir(&get(&client, &id).await);
        put(&folder, CONFIG);
        let name = folder.file_name().and_then(|name| name.to_str());
        let file = format!("{}/{CONFIG}", name.expect("name"));
        // The answer for one of them does not count for the next one.
        let question = asked(&client, "agents.reopen", reopening(&id, 1)).await;
        assert_eq!(question["files"], json!([file]));
        let answered = with(&reopening(&id, 1), &question, "use");
        call(&client, "agents.reopen", answered).await;
        on_again(&client, &id, 2).await;
        folders.push(id);
    }
    // The second answer keeps the first.
    let stored = chat.query("SELECT files FROM agents_folder_trust").await;
    let files: Vec<String> = serde_json::from_str(&stored[0]).expect("files");
    assert_eq!((stored.len(), files.len()), (1, 2));
}

#[tokio::test]
async fn an_instruction_that_opens_the_chat_asks_first() {
    let chat = Chat::launched();
    chat.write_script(answers_and_leaves());
    let client = chat.daemon.client().await;
    let id = chat.start(&client, "go").await;
    off(&client, &id).await;
    put(&chat.folder, CONFIG);
    let rows = chat.rows().await;
    let send = submission(&id, "next", text("next"), "send");
    let question = asked(&client, "agents.submit", send.clone()).await;
    assert_eq!(chat.rows().await, rows);
    assert_eq!(get(&client, &id).await["chat"]["generation"], 1);
    let answered = with(&send, &question, "use");
    for _ in 0..2 {
        let row = call(&client, "agents.submit", answered.clone()).await;
        assert_eq!(row["id"], "next");
    }
    chat.rows_when(|rows| rows.contains(&"next:accepted".into()))
        .await;
    assert_eq!(chat.told(), ["go", "next"]);
    assert_eq!(opens(&chat)[1]["trust"], "use");
}

/// A conversation whose tool is gone, with the reservation `a` behind an instruction that cannot
/// be confirmed, and the change that settles that one.
async fn unconfirmed(chat: &Chat, client: &Client, request: Value) -> (String, Value) {
    let silent = vec![turn_started(), turn_ended(), json!({"exit":0})];
    chat.write_script(on("instruct", silent));
    let id = start(client, request).await;
    off(client, &id).await;
    chat.write_script(json!([]));
    submit(client, &id, "a", "queue").await;
    let rows = chat.rows().await;
    let lost = rows[0].strip_suffix(":unknown").expect("unconfirmed");
    let settle = json!({"type":"settle","instruction":lost,"delivered":false});
    (id, settle)
}

/// The daemon has to open the tool by itself, and there is nobody to ask.
#[tokio::test]
async fn a_reservation_behind_an_unconfirmed_one_waits_for_the_answer() {
    for goes_on in ["at once", "resume", "queue", "reopen"] {
        let chat = Chat::launched();
        let client = chat.daemon.client().await;
        let (id, settle) = unconfirmed(&chat, &client, chat.request("go")).await;
        if goes_on == "at once" {
            change(&client, &id, settle).await;
            chat.rows_when(|rows| rows.contains(&"a:accepted".into()))
                .await;
            assert_eq!(chat.told(), ["go", "a"]);
            continue;
        }
        put(&chat.folder, CONFIG);
        let queue = change(&client, &id, settle).await;
        assert_eq!(queue["paused"], "trust");
        assert_eq!(chat.rows().await[1], "a:queued");
        let task = get(&client, &id).await;
        assert_eq!(task["chat"]["generation"], 1);
        let alert = task["attention"].clone();
        assert_eq!(alert["kind"], "idle");
        let message = "폴더의 도구 설정을 확인해야 이어 갑니다";
        assert_eq!(alert["message"], message);

        let resume = json!({"id":id,"generation":1,"change":{"type":"resume"}});
        let later = submission(&id, "b", text("b"), "queue");
        let (method, request) = match goes_on {
            "resume" => ("agents.queue", resume),
            "queue" => ("agents.submit", later),
            _ => ("agents.reopen", reopening(&id, 1)),
        };
        let question = asked(&client, method, request.clone()).await;
        assert_eq!(chat.rows().await.len(), 2);
        assert_eq!(get(&client, &id).await["attention"], alert, "told once");
        call(&client, method, with(&request, &question, "without")).await;
        on_again(&client, &id, 2).await;
        assert_eq!(opens(&chat)[1]["trust"], "without");
        if goes_on == "reopen" {
            // The user's own reopening sends nothing.
            assert_eq!(chat.record().await["paused"], "ended");
            assert_eq!(chat.told(), ["go"]);
            continue;
        }
        let last = if goes_on == "queue" { "b" } else { "a" };
        let done = format!("{last}:accepted");
        chat.rows_when(|rows| rows.contains(&done)).await;
        assert_eq!(chat.record().await["paused"], Value::Null);
        assert_eq!(chat.told()[..2], ["go", "a"]);
    }
}

#[tokio::test]
async fn what_the_user_settled_is_stored_when_the_tool_cannot_be_opened() {
    let chat = Chat::launched();
    let client = chat.daemon.client().await;
    let (id, settle) = unconfirmed(&chat, &client, chat.request("go")).await;
    let away = chat.folder.with_extension("away");
    std::fs::rename(&chat.folder, &away).expect("move");
    // No question is open, so none is told of.
    let queue = change(&client, &id, settle).await;
    assert_eq!(queue["paused"], "ended");
    assert_eq!(queue["items"].as_array().expect("items").len(), 1);
    let task = get(&client, &id).await;
    assert_eq!(task["chat"]["generation"], 1);
    assert_ne!(
        task["attention"]["message"],
        "폴더의 도구 설정을 확인해야 이어 갑니다"
    );
    assert_eq!(chat.told(), ["go"]);
}

#[tokio::test]
async fn an_answer_that_cannot_keep_the_choice_stops_the_daemon_too() {
    let chat = Chat::launched();
    let client = chat.daemon.client().await;
    let narrow = choosing(chat.request("go"), "narrow");
    let (id, settle) = unconfirmed(&chat, &client, narrow).await;
    put(&chat.folder, RIGHTS);
    let other = start_with(&client, &chat.request(""), "use").await;
    on_again(&client, &other, 1).await;
    let queue = change(&client, &id, settle).await;
    assert_eq!(queue["paused"], "trust");
    let resume = json!({"id":id,"generation":1,"change":{"type":"resume"}});
    let (code, _) = refused(&client, "agents.queue", resume).await;
    assert_eq!(code, "agents.setting_unknown");
    let send = submission(&id, "b", text("b"), "send");
    let (code, _) = refused(&client, "agents.submit", send).await;
    assert_eq!(code, "agents.setting_unknown");
    assert_eq!(chat.told(), ["go"]);
}

#[tokio::test]
async fn a_choice_the_folder_can_override_is_refused() {
    let chat = Chat::launched();
    let client = chat.daemon.client().await;
    put(&chat.folder, RIGHTS);
    let request = choosing(chat.request("hi"), "narrow");
    let question = asked(&client, "agents.start", request.clone()).await;
    let used = with(&request, &question, "use");
    let (code, detail) = refused(&client, "agents.start", used).await;
    assert_eq!(code, "agents.setting_unknown");
    assert_eq!(detail, json!({"key":"permission"}));
    assert_eq!(made(&chat).await, (0, 0));
    // Nothing was stored: the question comes again.
    let question = asked(&client, "agents.start", request.clone()).await;
    let id = start(&client, with(&request, &question, "without")).await;
    state(&client, &id, "idle").await;
    let open = &opens(&chat)[0];
    assert_eq!(open["trust"], "without");
    assert_eq!(open["settings"]["permission"], "narrow");
}

#[tokio::test]
async fn the_last_look_keeps_the_choice_too() {
    let chat = Chat::launched();
    let client = chat.daemon.client().await;
    let files = [(CONFIG, "{}"), (RIGHTS, "{}")];
    let project = project(&chat, &client, &files).await;
    let repo = chat.daemon.home.path().join("projects/app");
    let first = start_with(&client, &in_project(&project), "use").await;
    state(&client, &first, "idle").await;
    chat.daemon.git(&repo, &["branch", "both"]);
    chat.daemon.git(&repo, &["rm", "-q", RIGHTS]);
    chat.daemon.git(&repo, &["commit", "-qm", "narrower"]);
    let seen = chat.received().len();
    let mut request = choosing(in_worktree(&project), "narrow");
    request["target"]["baseBranch"] = json!("both");
    let id = start(&client, request).await;
    state(&client, &id, "failed").await;
    let failure = record(&chat, &id).await["failure"].clone();
    assert_eq!(
        failure,
        json!({"type":"open","why":{"type":"otherSettings"}})
    );
    assert_eq!(chat.received().len(), seen);
}

/// The profile `synth`, whose command decides the rights itself.
fn fixed(chat: &Chat) -> String {
    let plain = profile("synth", &chat.script);
    let decided = plain.replace("\"\nhooks", " --fixed\"\nhooks");
    assert_ne!(plain, decided);
    decided
}

#[tokio::test]
async fn a_command_that_decides_leaves_no_choice() {
    let mut chat = Chat::new();
    chat.daemon.write_config(&fixed(&chat));
    chat.daemon.launch();
    let client = chat.daemon.client().await;
    put(&chat.folder, CONFIG);
    let request = chat.request("hi");
    let question = asked(&client, "agents.start", request.clone()).await;
    assert_eq!(question["without"], false);
    let without = with(&request, &question, "without");
    let (code, _) = refused(&client, "agents.start", without).await;
    assert_eq!(code, "agents.invalid_input");
    let id = start(&client, with(&request, &question, "use")).await;
    state(&client, &id, "idle").await;

    let mut chat = Chat::launched();
    chat.write_script(answers_and_leaves());
    let client = chat.daemon.client().await;
    let id = start(&client, choosing(chat.request("hi"), "narrow")).await;
    off(&client, &id).await;
    drop(client);
    chat.terminate(PATIENCE).await;
    chat.daemon.write_config(&fixed(&chat));
    chat.relaunch();
    let client = chat.daemon.client().await;
    let (code, detail) = refused(&client, "agents.reopen", reopening(&id, 1)).await;
    assert_eq!(code, "agents.setting_unknown", "{detail}");
    assert_eq!(get(&client, &id).await["chat"]["generation"], 1);
}

#[tokio::test]
async fn a_tool_that_reads_its_own_folder_starts_in_an_empty_one() {
    let chat = Chat::launched();
    chat.write_script(answers_and_leaves());
    let client = chat.daemon.client().await;
    let setup = "[agent]\nsetup=['pwd']\n";
    let files = [(".devbox/devbox.toml", setup), (CONFIG, "{}")];
    let project = project(&chat, &client, &files).await;
    let id = start_with(&client, &in_worktree(&project), "without").await;
    let task = off(&client, &id).await;
    let empty = chat.daemon.paths.data_dir.join("agent-apart");
    let work = json!(workdir(&task));
    let first = &starts(&chat)[0];
    assert_eq!((&first["folder"], &first["asked"]), (&json!(empty), &work));
    let prepared = items(&client, &id).await;
    assert_eq!(json!(output(of_kind(&prepared, "preparation")[0])), work);

    std::fs::write(empty.join(".env"), "MINE=1").expect("file");
    call(&client, "agents.reopen", reopening(&id, 1)).await;
    let task = state(&client, &id, "failed").await;
    assert_eq!(task["reason"], "start_failed");
    assert_eq!(
        record(&chat, &id).await["failure"]["text"],
        format!(
            "비어 있어야 하는 폴더에 파일이 있습니다. 파일을 옮기세요: {}",
            empty.display()
        )
    );
    assert_eq!(starts(&chat).len(), 1);
    let kept = std::fs::read_to_string(empty.join(".env")).expect("file");
    assert_eq!(kept, "MINE=1");
    std::fs::rename(empty.join(".env"), chat.folder.join(".env")).expect("move");
    call(&client, "agents.reopen", reopening(&id, 2)).await;
    on_again(&client, &id, 3).await;
    assert_eq!(starts(&chat)[1]["folder"], json!(empty));
    let opened = opens(&chat);
    assert_eq!(opened[1]["conversation"]["used"], true);

    // With the settings in use the tool runs in the work folder.
    let mut again = chat.request("hi");
    put(&chat.folder, CONFIG);
    again["target"]["path"] = json!(chat.folder);
    let id = start_with(&client, &again, "use").await;
    off(&client, &id).await;
    assert_eq!(starts(&chat)[2]["folder"], json!(chat.folder));
}

#[tokio::test]
async fn the_answer_can_be_changed() {
    let chat = Chat::launched();
    let client = chat.daemon.client().await;
    put(&chat.folder, CONFIG);
    let id = start_with(&client, &chat.request("hi"), "without").await;
    state(&client, &id, "idle").await;
    // The tool is there and does nothing: only this asks again.
    let (code, _) = refused(&client, "agents.reopen", reopening(&id, 1)).await;
    assert_eq!(code, "agents.chat_open");
    let mut again = reopening(&id, 1);
    again["askAgain"] = json!(true);
    let question = asked(&client, "agents.reopen", again.clone()).await;
    assert_eq!(get(&client, &id).await["chat"]["generation"], 1);
    let task = call(&client, "agents.reopen", with(&again, &question, "use")).await;
    assert_eq!(task["chat"]["generation"], 2);
    on_again(&client, &id, 2).await;
    let opened = opens(&chat);
    assert_eq!(opened.len(), 2);
    assert_eq!(
        (&opened[0]["trust"], &opened[1]["trust"]),
        (&json!("without"), &json!("use"))
    );
    assert_eq!(
        opened[1]["conversation"]["id"],
        record(&chat, &id).await["conversation"]["id"]
    );
}
