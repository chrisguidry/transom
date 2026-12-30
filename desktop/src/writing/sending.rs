//! What a new message asks of the server: whom this person can write to,
//! and sending it.

use reqwest::header::LOCATION;
use reqwest::{Method, Response, StatusCode, Url};
use serde::Deserialize;
use serde_json::json;

use super::Message;
use crate::exchange::Exchange;
use crate::sync::client::{Client, Failure, Identity, TIMEOUT};

impl Client {
    /// Whom `name`, this person, can write to without waiting for them to
    /// allow it, those last written to first.
    pub async fn contacts(&self, name: &str) -> Result<Vec<Identity>, Failure> {
        #[derive(Deserialize)]
        struct Listed {
            contacts: Vec<Identity>,
        }
        let listed: Listed = self
            .json(self.request(Method::GET, self.url(&[name, "contacts"])))
            .await?;
        Ok(listed.contacts)
    }

    /// Sends `message`, and returns the exchange it made, or the one that
    /// an earlier try of it made. A former name's URL redirects to the
    /// name its owner has now.
    pub async fn write(&self, message: &Message) -> Result<Box<Exchange>, Failure> {
        let mut answer = self.post(self.url(&[&message.to]), message).await?;
        if answer.status() == StatusCode::PERMANENT_REDIRECT
            && let Some(now) = answer.headers().get(LOCATION)
            && let Ok(now) = now.to_str()
        {
            let mut url = self.url(&[]);
            url.set_path(now);
            answer = self.post(url, message).await?;
        }
        Ok(self.answered(answer).await?.json().await?)
    }

    async fn post(&self, url: Url, message: &Message) -> Result<Response, Failure> {
        let mut fields = json!({ "body": message.body });
        if message.ask {
            fields["prompt"] = json!("");
        }
        let request = self
            .request(Method::POST, url)
            .header("Idempotency-Key", &message.key)
            .json(&fields);
        Ok(request.timeout(TIMEOUT).send().await?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::exchange::State;
    use crate::testserver::Pair;

    /// A message from `@bob` to `to`.
    fn message(to: &str, ask: bool) -> Message {
        Message::new(to, "What changed?", ask).unwrap()
    }

    #[tokio::test]
    async fn the_contacts_are_those_this_person_allowed() {
        let pair = Pair::start().await;
        let contacts = pair.client().contacts("@bob").await.unwrap();
        let names: Vec<&str> = contacts.iter().map(|to| to.name.as_str()).collect();
        assert_eq!(names, ["alice"]);
    }

    /// An exchange's page asks each time it opens, so it stops offering a
    /// message to them.
    #[tokio::test]
    async fn one_that_stops_listening_is_a_contact_no_more() {
        let pair = Pair::start().await;
        let client = pair.client();
        let before = client.contacts("@bob").await.unwrap().len();
        let only_sends = json!({ "replies": false });
        pair.server
            .call(Method::PATCH, "/@alice", &pair.alice, only_sends)
            .await;
        let after = client.contacts("@bob").await.unwrap().len();
        assert_eq!((before, after), (1, 0));
    }

    #[tokio::test]
    async fn a_message_asks_or_only_tells() {
        let pair = Pair::start().await;
        let client = pair.client();
        let asked = client.write(&message("alice", true)).await.unwrap();
        let told = client.write(&message("alice", false)).await.unwrap();
        assert_eq!(
            (asked.state, asked.question, asked.message.body.as_deref()),
            (State::Open, true, Some("What changed?"))
        );
        assert!(!told.question);
    }

    #[tokio::test]
    async fn a_message_sent_again_is_the_same_exchange() {
        let pair = Pair::start().await;
        let (client, message) = (pair.client(), message("alice", true));
        let first = client.write(&message).await.unwrap();
        assert_eq!(client.write(&message).await.unwrap().id, first.id);
    }

    #[tokio::test]
    async fn a_message_to_a_former_name_reaches_its_owner() {
        let pair = Pair::start().await;
        let alice = pair.server.client(&pair.alice);
        let named = json!({ "name": "anna" });
        alice.change("@alice", named).await.unwrap();
        let sent = pair.client().write(&message("alice", true)).await.unwrap();
        assert_eq!(sent.to, "@anna");
    }

    #[tokio::test]
    async fn a_message_to_no_one_is_refused() {
        let pair = Pair::start().await;
        let refused = pair.client().write(&message("carol", true)).await;
        assert!(matches!(
            refused,
            Err(Failure::Refused { status: 404, reason, .. }) if reason == "no one is named carol"
        ));
    }
}
