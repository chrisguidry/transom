//! Consent, and the other exchanges `@transom` sends. A sender reaches a
//! recipient only once the recipient allows it. Until then its messages
//! are held as `pending`, and `@transom` asks the recipient, in an exchange
//! of its own, to allow or decline the sender. Between two individuals one
//! grant covers both directions: whoever allowed a sender can write to it.

use redis::AsyncCommands;

use super::changes;
use super::message::{Choice, Message, Urgency};
use super::records::{self, Exchange, Found, Purpose, State};
use crate::app::{App, Failure};
use crate::identities::records::{self as identities, Identity, Kind, TRANSOM};

/// Whether `sender` may send to `recipient` now: it is the recipient, or
/// `@transom`, or a member of the group it sends to, or the recipient
/// allowed it, or both are individuals and the sender allowed the
/// recipient, which asked to write to the sender then. That last is
/// worked out here and never stored, so it goes when the grant does. A
/// recipient that declined the sender is still asked, since its own answer
/// says more than what followed from a grant it was given.
pub(crate) async fn admits(app: &App, recipient: &Identity, sender: &str) -> Result<bool, Failure> {
    if sender == recipient.id || sender == TRANSOM {
        return Ok(true);
    }
    if recipient.kind == Kind::Group
        && identities::is_member(&app.store, &recipient.id, sender).await?
    {
        return Ok(true);
    }
    let mut connection = app.store.connection().await?;
    let (allowed, allows, declined): (bool, bool, bool) = redis::pipe()
        .sismember(app.store.key(&format!("accepts:{}", recipient.id)), sender)
        .sismember(app.store.key(&format!("accepts:{sender}")), &recipient.id)
        .sismember(app.store.key(&format!("declined:{}", recipient.id)), sender)
        .query_async(&mut connection)
        .await?;
    let answering = recipient.kind == Kind::Individual && allows && !declined;
    Ok(allowed || answering)
}

fn choice(label: &str, id: &str) -> Choice {
    Choice {
        label: label.to_owned(),
        description: None,
        id: Some(id.to_owned()),
        lasts: None,
    }
}

/// Sends `message` from `@transom` to `recipient`, for `purpose`, and
/// announces it, in `pipe`.
async fn from_transom(
    app: &App,
    recipient: &str,
    message: Message,
    purpose: Purpose,
    pipe: &mut redis::Pipeline,
) -> Result<Exchange, Failure> {
    let exchange = Exchange {
        id: records::new_id(),
        sender: TRANSOM.to_owned(),
        recipient: recipient.to_owned(),
        state: State::Open,
        message,
        reply: None,
        created: records::now(),
        expires: None,
        purpose: Some(purpose),
        replaces: None,
        repeats: 0,
        lasting: None,
        news: false,
    };
    records::create(pipe, &app.store, &exchange);
    super::announcing(app, &exchange, pipe).await?;
    Ok(exchange)
}

/// Holds `held` for the recipient's consent, and asks for it, unless an
/// earlier message from the same sender is already asking, in `pipe`.
pub(crate) async fn ask(
    app: &App,
    recipient: &Identity,
    held: &Exchange,
    pipe: &mut redis::Pipeline,
) -> Result<(), Failure> {
    let held_key = app
        .store
        .key(&format!("held:{}:{}", recipient.id, held.sender));
    pipe.rpush(&held_key, &held.id);
    request(app, recipient, held, pipe).await
}

/// Asks the recipient whether `held`'s sender may send to it, unless an
/// earlier message from the same sender is already asking, in `pipe`.
/// `held` is already in the list of what waits on the answer.
pub(crate) async fn request(
    app: &App,
    recipient: &Identity,
    held: &Exchange,
    pipe: &mut redis::Pipeline,
) -> Result<(), Failure> {
    let mut connection = app.store.connection().await?;
    let asking = app.store.key(&format!("consent:{}", recipient.id));
    let waiting: Option<String> = connection.hget(&asking, &held.sender).await?;
    if waiting.is_some() {
        return Ok(());
    }
    let sender = identities::identity(&app.store, &held.sender).await?.name;
    let first = held
        .message
        .summary
        .as_deref()
        .or(held.message.body.as_deref())
        .unwrap_or_default();
    let message = Message {
        summary: Some(format!("@{sender} wants to send you messages")),
        body: Some(format!(
            "@{sender} has not sent to @{} before. Its first message is held until you decide:\n\n\
             > {first}\n\n[Read the whole message](/exchanges/{})",
            recipient.name, held.id
        )),
        choices: vec![choice("Allow", "allow"), choice("Decline", "decline")],
        urgency: Urgency::Normal,
        disposition: None,
        ..Message::default()
    };
    let purpose = Purpose::Consent {
        sender: held.sender.clone(),
    };
    let request = from_transom(app, &recipient.id, message, purpose, pipe).await?;
    pipe.hset(asking, &held.sender, &request.id);
    Ok(())
}

/// The id of the exchange that invites `invitee` to join `group`, if one
/// is waiting for its reply.
pub(crate) async fn invitation(
    app: &App,
    group: &str,
    invitee: &str,
) -> Result<Option<String>, Failure> {
    let mut connection = app.store.connection().await?;
    let invitations = app.store.key(&format!("invitations:{group}"));
    Ok(connection.hget(&invitations, invitee).await?)
}

/// Invites `invitee` to join `group`, on behalf of `by`, unless an
/// invitation is already waiting. Returns the invitation's exchange id.
pub(crate) async fn invite(
    app: &App,
    group: &Identity,
    invitee: &Identity,
    by: &str,
) -> Result<String, Failure> {
    if let Some(id) = invitation(app, &group.id, &invitee.id).await? {
        return Ok(id);
    }
    let mut connection = app.store.connection().await?;
    let invitations = app.store.key(&format!("invitations:{}", group.id));
    let message = Message {
        summary: Some(format!("@{by} invites you to join @{}", group.name)),
        body: Some(format!(
            "Members of @{} receive everything sent to it, and any of them can reply.",
            group.name
        )),
        choices: vec![choice("Join", "join"), choice("Decline", "decline")],
        ..Message::default()
    };
    let purpose = Purpose::Invitation {
        group: group.id.clone(),
    };
    let mut pipe = redis::pipe();
    pipe.atomic();
    let invitation = from_transom(app, &invitee.id, message, purpose, &mut pipe).await?;
    pipe.hset(invitations, &invitee.id, &invitation.id);
    pipe.query_async::<()>(&mut connection).await?;
    Ok(invitation.id)
}

/// Does what a reply to one of `@transom`'s exchanges decided: allows or
/// declines a sender, or joins a group.
pub(crate) async fn settle(app: &App, exchange: &Exchange, choice: &str) -> Result<(), Failure> {
    match &exchange.purpose {
        Some(Purpose::Consent { sender }) => {
            decide(app, &exchange.recipient, sender, choice == "allow").await
        }
        Some(Purpose::Invitation { group }) => {
            let mut connection = app.store.connection().await?;
            let () = connection
                .hdel(
                    app.store.key(&format!("invitations:{group}")),
                    &exchange.recipient,
                )
                .await?;
            if choice == "join" {
                identities::add_member(&app.store, group, &exchange.recipient).await?;
                super::announce_groups(app, &exchange.recipient).await?;
            }
            Ok(())
        }
        None => Ok(()),
    }
}

/// Allows or declines `sender` for `recipient`, releasing or declining
/// every message held for it. One whose key a later message has, which
/// reached the recipient by the reverse rule of [`admits`], ends as
/// replaced and is never shown.
async fn decide(app: &App, recipient: &str, sender: &str, allow: bool) -> Result<(), Failure> {
    let mut connection = app.store.connection().await?;
    let accepts = app.store.key(&format!("accepts:{recipient}"));
    let declined = app.store.key(&format!("declined:{recipient}"));
    let mut deciding = redis::pipe();
    deciding.atomic();
    if allow {
        deciding.sadd(accepts, sender).srem(declined, sender);
    } else {
        deciding.sadd(declined, sender);
    }
    deciding.hdel(app.store.key(&format!("consent:{recipient}")), sender);
    let () = deciding.query_async(&mut connection).await?;
    let held_key = app.store.key(&format!("held:{recipient}:{sender}"));
    let held: Vec<String> = connection.lrange(&held_key, 0, -1).await?;
    let () = connection.del(&held_key).await?;
    for id in held {
        let to = match records::load(&app.store, &id).await? {
            _ if !allow => State::Declined,
            Found::Exchange(held)
                if held.lasting.is_none() && super::replacing::superseded(app, &held).await? =>
            {
                State::Replaced
            }
            _ => State::Open,
        };
        let (moved, _) = changes::transition(&app.store, &id, &[State::Pending], to).await?;
        if let (true, Found::Exchange(mut exchange)) =
            (moved, records::load(&app.store, &id).await?)
        {
            if allow && exchange.lasting.is_some() {
                open_ongoing(app, &exchange).await?;
                continue;
            }
            if !allow {
                app.metrics
                    .ended(exchange.message.is_question(), State::Declined);
            }
            let mut pipe = redis::pipe();
            pipe.atomic();
            let replacing = super::replacing::release(app, &mut exchange, &mut pipe).await?;
            super::announcing(app, &exchange, &mut pipe).await?;
            super::replacing::write(app, &mut exchange, &pipe, replacing).await?;
        }
    }
    Ok(())
}

/// Announces the start of an ongoing exchange that consent let through,
/// and schedules its urgent repeats from now. Updates while it was held
/// changed it in place, so it opens at its latest revision.
async fn open_ongoing(app: &App, exchange: &Exchange) -> Result<(), Failure> {
    let now = records::now();
    let mut pipe = redis::pipe();
    pipe.atomic();
    super::repeats::schedule(&mut pipe, app, exchange, now);
    changes::publish(&mut pipe, &app.store, exchange);
    let item = super::ongoing::outbox::enqueue(&mut pipe, app, exchange, "start", "", now);
    let mut connection = app.store.connection().await?;
    pipe.query_async::<()>(&mut connection).await?;
    super::ongoing::outbox::send(app, &[item]).await
}
