use super::*;

#[tokio::test]
async fn codex_admits_only_one_server_per_generation() {
    for number in 1..=2 {
        generation(Buffer::default(), number, false, async |f| {
            let first = f.welcome().await;
            let mut client = daemon(f).await;
            if number == 1 {
                let mut waiting = f.server(b'p').await;
                drop(first);
                assert_eq!(reply(&mut waiting).await.0, ToServer::Closed);
            } else {
                drop(first);
            }
            state(&mut client, AskerState::Left).await;
            let mut late = f.server(b'p').await;
            assert_eq!(reply(&mut late).await.0, ToServer::Closed);
        })
        .await;
    }
}

// codex-sub-5:87 starts a second server from the same tool, with its own pipe.
#[tokio::test]
async fn an_inner_agent_has_no_tools() {
    generation(Buffer::default(), 1, false, async |f| {
        let mut parent = f.welcome().await;
        let mut client = daemon(f).await;
        let mut inner = f.server(b'p').await;
        assert_eq!(reply(&mut inner).await, (ToServer::Closed, vec![]));
        call(&mut parent, 1).await;
        asked(&mut client, 1).await;
        answer(&client, "1", "parent");
        assert_eq!(reply(&mut parent).await.1, b"parent");
    })
    .await;
}
