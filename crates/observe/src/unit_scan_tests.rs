//! A private manager lists rows in the supplied order and returns properties only for the
//! names passed to show. Its fragment directory deliberately does not exist on disk.
use super::*;

const MANAGER: &str = r#"here=${0%/*}
case "$1/$2" in
  --user/list-units) cat "$here/list"; exit ;;
  --user/show) [ "$5" = -- ] || exit 8; shift 5 ;;
  *) exit 9 ;;
esac
echo "$#" >> "$here/sizes"
for name do
  case "$name" in
    fail.service) exit 1 ;;
    package-*) fragment="/usr/lib/systemd/user/$name" ;;
    z-worker@one.service) fragment="$here/absent-unit-dir/z-worker@.service" ;;
    *) fragment="$here/absent-unit-dir/$name" ;;
  esac
  printf 'Id=%s\nLoadState=loaded\nFragmentPath=%s\n' "$name" "$fragment"
  case "$name" in
    a.timer) printf 'Triggers=z-worker@one.service\n' ;;
    z-worker@one.service) printf 'WorkingDirectory=/home/u/projects/app/jobs\n' ;;
  esac
  printf '\n'
done
"#;

fn write_list(dir: &Path, names: &[String]) {
    let rows: Vec<_> = names
        .iter()
        .map(|name| serde_json::json!({"unit":name}))
        .collect();
    std::fs::write(
        dir.join("list"),
        serde_json::to_vec(&rows).expect("list JSON"),
    )
    .expect("fixture list");
}

fn packages(count: usize) -> Vec<String> {
    (0..count)
        .map(|i| format!("package-{i:04}.service"))
        .collect()
}

async fn scan(program: &Path, names: &[String]) -> R<UnitsResult> {
    let dir = program.parent().expect("fixture directory");
    write_list(dir, names);
    snapshot(
        program,
        Duration::from_secs(5),
        &dir.join("absent-unit-dir"),
        &roots(),
    )
    .await
}

#[tokio::test]
async fn package_rows_do_not_hide_late_owned_units_or_indicate_truncation() {
    let dir = tempfile::tempdir().expect("fixture");
    let program = fake(dir.path(), MANAGER);
    let mut rows = packages(620);
    let packages_only = scan(&program, &rows).await.expect("package-only snapshot");
    assert!(packages_only.items.is_empty());
    assert!(
        !packages_only.truncated,
        "package-only names cannot truncate user-owned results"
    );
    rows.insert(256, "a.timer".into());
    rows.push("z-worker@one.service".into());
    let result = scan(&program, &rows).await.expect("late owned rows");
    assert_eq!(names(&result.items), ["a.timer", "z-worker@one.service"]);
    assert_eq!(result.items[0].project_id.as_deref(), Some("app"));
    assert!(!result.truncated);
    let sizes = std::fs::read_to_string(dir.path().join("sizes")).expect("read-only batches");
    assert_eq!(
        sizes.lines().collect::<Vec<_>>(),
        ["256", "256", "108", "256", "256", "110"]
    );
}

#[tokio::test]
async fn the_response_cap_counts_distinct_owned_rows_and_keeps_cross_batch_timer_projects() {
    let dir = tempfile::tempdir().expect("fixture");
    let program = fake(dir.path(), MANAGER);
    for owned in [256, 257] {
        let mut rows = packages(620);
        rows.push("a.timer".into());
        rows.extend((0..owned - 2).map(|i| format!("job-{i:03}.service")));
        rows.push("z-worker@one.service".into());
        rows.push("z-worker@one.service".into());
        rows.extend((0..256).map(|i| format!("package-late-{i:03}.service")));
        let result = scan(&program, &rows).await.expect("bounded result");
        assert_eq!(result.items.len(), 256);
        assert_eq!(result.truncated, owned > 256);
        assert_eq!(result.items[0].name, "a.timer");
        assert_eq!(result.items[0].project_id.as_deref(), Some("app"));
        assert_eq!(
            result
                .items
                .iter()
                .any(|u| u.name == "z-worker@one.service"),
            owned == 256
        );
    }
}

#[tokio::test]
async fn a_failure_in_a_late_property_batch_returns_an_error_even_after_finding_owned_rows() {
    let dir = tempfile::tempdir().expect("fixture");
    let program = fake(dir.path(), MANAGER);
    let mut rows: Vec<_> = (0..257).map(|i| format!("job-{i:03}.service")).collect();
    rows.push("fail.service".into());
    assert!(matches!(
        code(scan(&program, &rows).await),
        ObserveError::SourceUnavailable
    ));
}

#[tokio::test]
async fn property_batches_share_one_stdout_budget() {
    let dir = tempfile::tempdir().expect("fixture");
    write_list(dir.path(), &packages(257));
    for bytes in [MAX_OUTPUT / 2, MAX_OUTPUT / 2 + 1] {
        let program = fake(
            dir.path(),
            &format!(
                r#"case "$2" in list-units) cat "${{0%/*}}/list" ;; show) exec head -c {bytes} /dev/zero ;; *) exit 1 ;; esac"#
            ),
        );
        let result = listed(&program).await;
        if bytes == MAX_OUTPUT / 2 {
            assert!(result.expect("exact cumulative boundary").items.is_empty());
        } else {
            assert!(matches!(code(result), ObserveError::LimitExceeded));
        }
    }
}

#[tokio::test]
async fn property_batches_share_one_timeout() {
    let dir = tempfile::tempdir().expect("fixture");
    write_list(dir.path(), &packages(620));
    let program = fake(
        dir.path(),
        r#"case "$2" in list-units) cat "${0%/*}/list" ;; show) exec sleep 0.15 ;; *) exit 1 ;; esac"#,
    );
    let result = snapshot(&program, Duration::from_millis(350), dir.path(), &roots()).await;
    assert!(matches!(code(result), ObserveError::SourceUnavailable));
}
