//! Curated registration, Task 6 step 3: concurrency between the speaker approval cascade and the
//! attendee flow. Every scenario runs many rounds; each round releases both calls from one
//! `Barrier` on their own tasks and then asserts a state that is the same for every interleaving:
//! no deadlock (a total timeout), only documented outcomes (never a 500/503), no double release
//! of a seat, and the counter invariants (`INV-02`, `INV-04`).

use std::{sync::Arc, time::Duration};

use event_platform::{
    authz::Actor,
    errors::AppError,
    services::{
        registrations::{self},
        speaker_submissions::{self, NewProposalInput},
    },
};
use serial_test::serial;
use tokio::sync::Barrier;

use super::support_world::{scalar, world, World, VALID_REASON};

const ROUNDS: u32 = 20;
const TOTAL_TIMEOUT: Duration = Duration::from_secs(180);

type Out = Result<(), AppError>;

fn code(out: &Out) -> &'static str {
    match out {
        Ok(()) => "ok",
        Err(e) => e.code(),
    }
}

fn assert_codes(outs: &[&Out], allowed: &[&str], what: &str) {
    for out in outs {
        assert!(
            allowed.contains(&code(out)),
            "{what}: unexpected outcome {out:?} (allowed {allowed:?})"
        );
    }
}

/// Run two futures released together; both must finish.
async fn race2<A, B>(a: A, b: B) -> (Out, Out)
where
    A: std::future::Future<Output = Out> + Send + 'static,
    B: std::future::Future<Output = Out> + Send + 'static,
{
    let barrier = Arc::new(Barrier::new(2));
    let (ba, bb) = (barrier.clone(), barrier);
    let ha = tokio::spawn(async move {
        ba.wait().await;
        a.await
    });
    let hb = tokio::spawn(async move {
        bb.wait().await;
        b.await
    });
    (ha.await.expect("task a"), hb.await.expect("task b"))
}

fn proposal(title: &str, with_attendee: bool) -> NewProposalInput {
    NewProposalInput {
        topic_title: title.to_string(),
        topic_description: None,
        speaker_bio: None,
        tags: vec![],
        estimated_duration_minutes: None,
        notes_to_admin: None,
        apply_as_attendee: with_attendee.then_some(true),
        attendee_reason: with_attendee.then(|| VALID_REASON.to_string()),
        speaker_share_slides: None,
        speaker_allow_public_slides: None,
        save_as_default_bio: None,
        topic_request_id: None,
    }
}

struct Fixture {
    event_pid: String,
    event_id: i64,
    submission: String,
    attendee: String,
}

/// One event, one user holding both a pending speaker proposal and an attendee row (`pending`,
/// or `registered` when `register`).
async fn fixture(w: &World, user: &Actor, register: bool, extra: &[(&str, &str)]) -> Fixture {
    let mut all: Vec<(&str, &str)> = vec![
        ("speaker_applications_enabled", "true"),
        ("max_speakers", "5"),
    ];
    all.extend_from_slice(extra);
    let (event_pid, event_id) = w.event(10, &[], &all).await;
    let (sub, _, _, result) = speaker_submissions::submit_proposal(
        &w.ctx,
        user,
        &event_pid,
        proposal("Racing talk", true),
    )
    .await
    .expect("submit");
    assert_eq!(result, "created");
    let attendee = scalar(
        &w.ctx,
        &format!(
            "SELECT id AS n FROM event_participations WHERE event_id = {event_id} \
             AND user_id = {} AND participation_type = 'attendee'",
            user.id
        ),
    )
    .await;
    let attendee_pid = pid_text(w, attendee).await;
    if register {
        registrations::approve(&w.ctx, &w.admin_actor, &attendee_pid, None)
            .await
            .expect("approve attendee");
        assert_eq!(w.event_row(&event_pid).await.registered_count, 1);
    }
    Fixture {
        event_pid,
        event_id,
        submission: sub.pid.to_string(),
        attendee: attendee_pid,
    }
}

async fn pid_text(w: &World, participation_id: i64) -> String {
    use sea_orm::{ConnectionTrait, DbBackend, Statement};
    w.ctx
        .db
        .query_one_raw(Statement::from_string(
            DbBackend::Postgres,
            format!(
                "SELECT pid::text AS p FROM event_participations WHERE id = {participation_id}"
            ),
        ))
        .await
        .unwrap()
        .unwrap()
        .try_get::<String>("", "p")
        .unwrap()
}

fn spk_approve(
    w: &World,
    admin: &Actor,
    submission: &str,
    confirm: bool,
) -> impl std::future::Future<Output = Out> + Send + 'static {
    let (ctx, admin, submission) = (w.ctx.clone(), admin.clone(), submission.to_string());
    async move {
        speaker_submissions::admin_approve_with_confirmation(
            &ctx,
            &admin,
            &submission,
            None,
            confirm,
        )
        .await
        .map(|_| ())
    }
}

async fn assert_transferred(w: &World, f: &Fixture) {
    assert_eq!(w.status_of(&f.attendee).await, "cancelled");
    let ev = w.event_row(&f.event_pid).await;
    assert_eq!(ev.registered_count, 0, "the seat is released exactly once");
    assert_eq!(ev.approved_speaker_count, 1);
    assert_eq!(
        scalar(
            &w.ctx,
            &format!(
                "SELECT count(*) AS n FROM event_tickets t JOIN event_participations p ON p.id = t.participation_id \
                 WHERE p.event_id = {} AND p.participation_type = 'speaker'",
                f.event_id
            )
        )
        .await,
        1,
        "exactly one speaker ticket"
    );
    w.assert_invariant().await;
}

/// Speaker approve vs attendee approve for the same person: whichever runs first, the person ends
/// as an approved speaker with a cancelled attendee row and no seat held.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn speaker_approve_vs_attendee_approve() {
    tokio::time::timeout(TOTAL_TIMEOUT, async {
        let w = world().await;
        let admins = w.admins("cs-a-adm-", 2).await;
        let users = w.users("cs-a-usr-", ROUNDS as usize).await;
        for user in &users {
            let f = fixture(&w, user, false, &[]).await;
            let (ctx, a1) = (w.ctx.clone(), admins[1].clone());
            let attendee = f.attendee.clone();
            let (spk, att) = race2(
                spk_approve(&w, &admins[0], &f.submission, true),
                async move {
                    registrations::approve_confirmed(&ctx, &a1, &attendee, None, true)
                        .await
                        .map(|_| ())
                },
            )
            .await;
            assert_codes(&[&spk], &["ok"], "speaker approve");
            assert_codes(
                &[&att],
                &["ok", "registration_not_pending", "registration_not_active"],
                "attendee approve",
            );
            assert_transferred(&w, &f).await;
        }
    })
    .await
    .expect("deadlock: the scenario did not finish");
}

/// Speaker approve vs the person cancelling their own registered seat: one seat release only.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn speaker_approve_vs_attendee_cancel() {
    tokio::time::timeout(TOTAL_TIMEOUT, async {
        let w = world().await;
        let users = w.users("cs-b-usr-", ROUNDS as usize).await;
        for user in &users {
            let f = fixture(&w, user, true, &[]).await;
            let (ctx, actor, attendee) = (w.ctx.clone(), user.clone(), f.attendee.clone());
            let (spk, cancel) = race2(
                spk_approve(&w, &w.admin_actor, &f.submission, true),
                async move {
                    registrations::cancel_with_reason(&ctx, &actor, &attendee, None)
                        .await
                        .map(|_| ())
                },
            )
            .await;
            assert_codes(&[&spk], &["ok"], "speaker approve");
            assert_codes(
                &[&cancel],
                &["ok", "registration_not_active", "registration_not_pending"],
                "attendee cancel",
            );
            assert_transferred(&w, &f).await;
        }
    })
    .await
    .expect("deadlock: the scenario did not finish");
}

/// Speaker approve vs speaker reject by two admins:
/// - if `reject` locks first (`pending -> rejected`), `approve` gets `submission_not_pending` and
///   the attendee row stays `registered`;
/// - if `approve` locks first (`pending -> approved`, cancelling the attendee row), `reject`
///   subsequently executes post-approval rejection (`approved -> rejected`), releasing the speaker slot.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn speaker_approve_vs_speaker_reject() {
    tokio::time::timeout(TOTAL_TIMEOUT, async {
        let w = world().await;
        let admins = w.admins("cs-c-adm-", 2).await;
        let users = w.users("cs-c-usr-", ROUNDS as usize).await;
        let (mut approved_then_rejected, mut rejected_first) = (0, 0);
        for user in &users {
            let f = fixture(&w, user, true, &[]).await;
            let (ctx, a1, sub) = (w.ctx.clone(), admins[1].clone(), f.submission.clone());
            let (approve, reject) = race2(
                spk_approve(&w, &admins[0], &f.submission, true),
                async move {
                    speaker_submissions::admin_reject(&ctx, &a1, &sub, "Not this time".into())
                        .await
                        .map(|_| ())
                },
            )
            .await;
            assert_codes(&[&approve], &["ok", "submission_not_pending"], "approve");
            assert_codes(&[&reject], &["ok"], "reject");
            let status = scalar(
                &w.ctx,
                &format!(
                    "SELECT count(*) AS n FROM event_participations WHERE event_id = {} \
                     AND participation_type = 'speaker' AND status = 'approved'",
                    f.event_id
                ),
            )
            .await;
            assert_eq!(status, 0, "speaker ends rejected under either serialization");
            if code(&approve) == "ok" {
                approved_then_rejected += 1;
                assert_eq!(w.status_of(&f.attendee).await, "cancelled");
                let ev = w.event_row(&f.event_pid).await;
                assert_eq!((ev.registered_count, ev.approved_speaker_count), (0, 0));
            } else {
                rejected_first += 1;
                assert_eq!(w.status_of(&f.attendee).await, "registered");
                let ev = w.event_row(&f.event_pid).await;
                assert_eq!((ev.registered_count, ev.approved_speaker_count), (1, 0));
            }
            w.assert_invariant().await;
        }
        eprintln!(
            "speaker approve vs reject: approved_then_rejected={approved_then_rejected}, rejected_first={rejected_first}"
        );
    })
    .await
    .expect("deadlock: the scenario did not finish");
}

/// Two admins approving two different proposals near the speaker limit: with the limit at 1 and
/// no confirmation exactly one succeeds, the other gets `confirmation_required`, never an error.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn two_admins_approving_near_the_speaker_limit() {
    tokio::time::timeout(TOTAL_TIMEOUT, async {
        let w = world().await;
        let admins = w.admins("cs-d-adm-", 2).await;
        let users = w.users("cs-d-usr-", ROUNDS as usize * 2).await;
        for pair in users.chunks(2) {
            let (event_pid, event_id) = w
                .event(
                    10,
                    &[],
                    &[("speaker_applications_enabled", "true"), ("max_speakers", "1")],
                )
                .await;
            let mut subs = Vec::new();
            for user in pair {
                let (sub, _, _, _) = speaker_submissions::submit_proposal(
                    &w.ctx,
                    user,
                    &event_pid,
                    proposal("Near the limit", false),
                )
                .await
                .expect("submit");
                subs.push(sub.pid.to_string());
            }
            let (x, y) = race2(
                spk_approve(&w, &admins[0], &subs[0], false),
                spk_approve(&w, &admins[1], &subs[1], false),
            )
            .await;
            assert_codes(&[&x, &y], &["ok", "confirmation_required"], "limit race");
            assert_eq!(
                [&x, &y].iter().filter(|o| code(o) == "ok").count(),
                1,
                "exactly one approval fits: {x:?} / {y:?}"
            );
            let ev = w.event_row(&event_pid).await;
            assert_eq!(ev.approved_speaker_count, 1);
            assert_eq!(
                scalar(
                    &w.ctx,
                    &format!(
                        "SELECT count(*) AS n FROM event_participations WHERE event_id = {event_id} \
                         AND participation_type = 'speaker' AND status = 'approved'"
                    )
                )
                .await,
                1
            );
            w.assert_invariant().await;
        }
    })
    .await
    .expect("deadlock: the scenario did not finish");
}

/// Finalize (reject every pending) vs a manual add of the same pending applicant: the person ends
/// `registered`, one seat is counted, and finalize still succeeds.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
#[serial]
async fn finalize_vs_manual_add() {
    tokio::time::timeout(TOTAL_TIMEOUT, async {
        let w = world().await;
        let admins = w.admins("cs-e-adm-", 2).await;
        let users = w.users("cs-e-usr-", ROUNDS as usize * 2).await;
        for pair in users.chunks(2) {
            let (event_pid, event_id) = w.event(10, &[], &[]).await;
            let (target, bystander) = (&pair[0], &pair[1]);
            registrations::apply(&w.ctx, target, &event_pid, VALID_REASON)
                .await
                .expect("apply target");
            let (_, _, _) = registrations::apply(&w.ctx, bystander, &event_pid, VALID_REASON)
                .await
                .expect("apply bystander");
            let (ctx_a, a0, ev_a) = (w.ctx.clone(), admins[0].clone(), event_pid.clone());
            let (ctx_b, a1, ev_b, target_pid) = (
                w.ctx.clone(),
                admins[1].clone(),
                event_pid.clone(),
                target.pid.to_string(),
            );
            let (fin, add) = race2(
                async move {
                    registrations::finalize(&ctx_a, &a0, &ev_a, true)
                        .await
                        .map(|_| ())
                },
                async move {
                    registrations::manual_add(&ctx_b, &a1, &ev_b, &target_pid, None, true)
                        .await
                        .map(|_| ())
                },
            )
            .await;
            assert_codes(&[&fin], &["ok"], "finalize");
            assert_codes(&[&add], &["ok"], "manual add");
            let registered = scalar(
                &w.ctx,
                &format!(
                    "SELECT count(*) AS n FROM event_participations WHERE event_id = {event_id} \
                     AND user_id = {} AND participation_type = 'attendee' AND status = 'registered'",
                    target.id
                ),
            )
            .await;
            assert_eq!(registered, 1, "the manually added person holds one seat");
            assert_eq!(w.event_row(&event_pid).await.registered_count, 1);
            assert_eq!(
                scalar(
                    &w.ctx,
                    &format!(
                        "SELECT count(*) AS n FROM event_participations WHERE event_id = {event_id} \
                         AND user_id = {} AND participation_type = 'attendee' AND status = 'pending'",
                        bystander.id
                    )
                )
                .await,
                0,
                "finalize rejected the other pending applicant"
            );
            w.assert_invariant().await;
        }
    })
    .await
    .expect("deadlock: the scenario did not finish");
}
