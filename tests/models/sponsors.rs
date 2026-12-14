//! Model tests for sponsor catalog validation, URL security, ETag preconditions, and canonical sorting (`P3-F01`).

use std::str::FromStr;

use chrono::Utc;
use event_platform::{
    app::App,
    errors::AppError,
    models::{
        _entities::{event_sponsors, sponsor_logos, sponsors},
        event_sponsors::{
            cmp_event_sponsor_rows, count_events_by_sponsor, load_for_event,
            ResolvedEventSponsorRow,
        },
        sponsor_logos::parse_if_match_logo_version,
        sponsors::{
            fold_sponsor_name, normalize_public_https_url, normalize_sponsor_name,
            validate_promo_pair, CommunityPartnerTier, EventSponsorTier,
        },
    },
};
use loco_rs::testing::prelude::*;
use sea_orm::{ActiveModelTrait, ActiveValue::Set};
use serial_test::serial;
use uuid::Uuid;

use crate::support::{create_admin, insert_event, row as event_row};

#[test]
fn sponsor_name_folding_url_guard_and_if_match_parsing() {
    assert_eq!(
        normalize_sponsor_name("  VNG Cloud  ").unwrap(),
        "VNG Cloud"
    );
    assert!(normalize_sponsor_name("A").is_err());
    assert!(normalize_sponsor_name("Line1\nLine2").is_err());

    let folded = fold_sponsor_name("Công ty Đà Nẵng Tech");
    assert!(folded.contains("cong ty da nang tech"), "{folded}");

    assert_eq!(
        normalize_public_https_url("website_url", Some(" https://aws.amazon.com/ ".into()))
            .unwrap()
            .as_deref(),
        Some("https://aws.amazon.com/")
    );
    for unsafe_url in [
        "http://aws.amazon.com",
        "https://localhost/admin",
        "https://127.0.0.1/callback",
        "https://10.0.0.1/internal",
        "https://169.254.169.254/latest/meta-data/",
        "https://user:pass@aws.amazon.com/",
        "https://aws.amazon.com/has space",
    ] {
        assert!(
            normalize_public_https_url("website_url", Some(unsafe_url.to_string())).is_err(),
            "must reject {unsafe_url}"
        );
    }

    assert!(validate_promo_pair(None, Some("Claim"), "promo_label").is_err());
    assert!(
        validate_promo_pair(Some("https://aws.amazon.com"), Some("Claim"), "promo_label").is_ok()
    );

    assert_eq!(parse_if_match_logo_version(Some("\"v0\"")).unwrap(), 0);
    assert_eq!(parse_if_match_logo_version(Some("\"v42\"")).unwrap(), 42);
    assert!(matches!(
        parse_if_match_logo_version(None),
        Err(AppError::PreconditionRequired)
    ));
    assert!(matches!(
        parse_if_match_logo_version(Some("W/\"v1\"")),
        Err(AppError::InvalidRequest(_))
    ));
    assert!(matches!(
        parse_if_match_logo_version(Some("v1")),
        Err(AppError::InvalidRequest(_))
    ));

    assert_eq!(
        CommunityPartnerTier::from_str("principal").unwrap().rank(),
        0
    );
    assert_eq!(EventSponsorTier::from_str("platinum").unwrap().rank(), 0);
    assert_eq!(EventSponsorTier::from_str("media").unwrap().rank(), 6);
}

fn dummy_row(id: i64, tier: &str, display_order: i32, name: &str) -> ResolvedEventSponsorRow {
    let now = Utc::now().fixed_offset();
    ResolvedEventSponsorRow {
        attachment: event_sponsors::Model {
            id,
            pid: Uuid::new_v4(),
            event_id: 1,
            sponsor_id: id,
            tier: tier.to_string(),
            display_order,
            is_visible: true,
            custom_note: None,
            override_promo_url: None,
            override_promo_label: None,
            created_by: 1,
            updated_by: None,
            created_at: now,
            updated_at: now,
        },
        sponsor: sponsors::Model {
            id,
            pid: Uuid::new_v4(),
            name: name.to_string(),
            name_folded: name.to_lowercase(),
            description: None,
            website_url: None,
            promo_url: None,
            promo_label: None,
            is_community_partner: false,
            community_partner_tier: None,
            community_display_order: 100,
            status: "active".to_string(),
            logo_version: 0,
            created_by: 1,
            updated_by: None,
            archived_at: None,
            created_at: now,
            updated_at: now,
        },
        active_logo: None,
        effective_promo_url: None,
        effective_promo_label: None,
    }
}

#[test]
fn canonical_event_sponsor_sort_respects_tier_order_and_name() {
    let mut rows = [
        dummy_row(1, "media", 0, "Media Org"),
        dummy_row(2, "gold", 2, "Beta Corp"),
        dummy_row(3, "gold", 2, "Alpha Corp"),
        dummy_row(4, "platinum", 10, "Zeta Cloud"),
    ];
    rows.sort_by(cmp_event_sponsor_rows);
    let ordered: Vec<&str> = rows.iter().map(|r| r.sponsor.name.as_str()).collect();
    assert_eq!(
        ordered,
        vec!["Zeta Cloud", "Alpha Corp", "Beta Corp", "Media Org"]
    );
}

#[tokio::test]
#[serial]
async fn event_sponsor_loader_filters_visibility_and_batches_counts() {
    let boot = boot_test::<App>().await.unwrap();
    let ctx = &boot.app_context;
    let admin = create_admin(ctx, "model-sponsor-admin@example.test").await;
    let ev_pid = insert_event(
        ctx,
        admin.id,
        "published",
        &[("title", "'Sponsor Model Event'")],
    )
    .await;
    let ev = event_row(ctx, &ev_pid).await;
    let now = Utc::now().fixed_offset();

    let s1 = sponsors::ActiveModel {
        pid: Set(Uuid::new_v4()),
        name: Set("Visible Gold".to_string()),
        name_folded: Set("visible gold".to_string()),
        promo_url: Set(Some("https://gold.example.com/default".to_string())),
        promo_label: Set(Some("Default Perk".to_string())),
        status: Set("active".to_string()),
        logo_version: Set(1),
        created_by: Set(admin.id),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(&ctx.db)
    .await
    .unwrap();

    let s2 = sponsors::ActiveModel {
        pid: Set(Uuid::new_v4()),
        name: Set("Hidden Platinum".to_string()),
        name_folded: Set("hidden platinum".to_string()),
        status: Set("active".to_string()),
        logo_version: Set(0),
        created_by: Set(admin.id),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(&ctx.db)
    .await
    .unwrap();

    sponsor_logos::ActiveModel {
        pid: Set(Uuid::new_v4()),
        sponsor_id: Set(s1.id),
        object_key: Set(format!("sponsor-logos/{}/{}.webp", s1.pid, Uuid::new_v4())),
        status: Set("active".to_string()),
        content_type: Set("image/webp".to_string()),
        size_bytes: Set(512),
        width: Set(128),
        height: Set(64),
        sha256: Set("b".repeat(64)),
        uploaded_by: Set(admin.id),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(&ctx.db)
    .await
    .unwrap();

    event_sponsors::ActiveModel {
        pid: Set(Uuid::new_v4()),
        event_id: Set(ev.id),
        sponsor_id: Set(s1.id),
        tier: Set("gold".to_string()),
        display_order: Set(0),
        is_visible: Set(true),
        override_promo_url: Set(Some("https://gold.example.com/override".to_string())),
        override_promo_label: Set(Some("Event Perk".to_string())),
        created_by: Set(admin.id),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(&ctx.db)
    .await
    .unwrap();

    event_sponsors::ActiveModel {
        pid: Set(Uuid::new_v4()),
        event_id: Set(ev.id),
        sponsor_id: Set(s2.id),
        tier: Set("platinum".to_string()),
        display_order: Set(0),
        is_visible: Set(false),
        created_by: Set(admin.id),
        created_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(&ctx.db)
    .await
    .unwrap();

    let all_rows = load_for_event(&ctx.db, ev.id, false).await.unwrap();
    assert_eq!(all_rows.len(), 2);
    assert_eq!(all_rows[0].sponsor.id, s2.id); // platinum ranks before gold

    let public_rows = load_for_event(&ctx.db, ev.id, true).await.unwrap();
    assert_eq!(public_rows.len(), 1);
    assert_eq!(public_rows[0].sponsor.id, s1.id);
    assert!(public_rows[0].active_logo.is_some());
    assert_eq!(
        public_rows[0].effective_promo_url.as_deref(),
        Some("https://gold.example.com/override")
    );
    assert_eq!(
        public_rows[0].effective_promo_label.as_deref(),
        Some("Event Perk")
    );

    let counts = count_events_by_sponsor(&ctx.db, &[s1.id, s2.id])
        .await
        .unwrap();
    assert_eq!(counts.get(&s1.id).copied(), Some(1));
    assert_eq!(counts.get(&s2.id).copied(), Some(1));
}
