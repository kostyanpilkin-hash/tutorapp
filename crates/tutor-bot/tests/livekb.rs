//! Live smoke: sends the exact reply-keyboard payload through Bot::send
//! against the real Bot API. NOT part of CI — run manually with
//! TUTOR_LIVE_TOKEN and TUTOR_LIVE_CHAT set. Ignored by default.
use tutor_bot::api::Bot;
use tutor_bot::messages;

#[test]
#[ignore]
fn live_reply_keyboard_send() {
    let token = std::env::var("TUTOR_LIVE_TOKEN").expect("TUTOR_LIVE_TOKEN");
    let chat: i64 = std::env::var("TUTOR_LIVE_CHAT").expect("TUTOR_LIVE_CHAT").parse().unwrap();
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    rt.block_on(async {
        let bot = Bot::new(&token);
        let t = messages::texts_for(Some("ru".into()));
        let r = bot
            .send(chat, t.keyboard_on(), Some(messages::reply_keyboard(&t)), true)
            .await;
        match &r {
            Ok(m) => println!("SEND OK id={}", m.message_id),
            Err(e) => println!("SEND ERR: {}", e),
        }
        assert!(r.is_ok(), "send failed: {:?}", r.err());
    });
}
