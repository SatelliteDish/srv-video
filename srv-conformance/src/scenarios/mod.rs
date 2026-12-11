//! Everything a host has to do. These are ported from `srv-daemon`'s API tests and `srv-mobile`'s
//! integration tests, minus what can't be seen from outside (files on disk, the worker's state).
use anyhow::Result;
use futures_util::future::BoxFuture;
use std::sync::Arc;

use crate::harness::Ctx;

mod access;
mod auth;
mod feeds;
pub mod media;
mod social;
mod videos;

/// What a host has to be set up with for a scenario to apply.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Needs {
    Anything,
    Transcoding,
    NoTranscoding,
    LargeUpload,
}

pub struct Scenario {
    pub name: &'static str,
    pub needs: Needs,
    pub run: fn(Arc<Ctx>) -> BoxFuture<'static, Result<()>>,
}

macro_rules! scenarios {
    ($($needs:ident $module:ident::$name:ident),+ $(,)?) => {
        vec![$(Scenario {
            name: concat!(stringify!($module), "::", stringify!($name)),
            needs: Needs::$needs,
            run: |ctx| Box::pin($module::$name(ctx)),
        }),+]
    };
}

pub fn all() -> Vec<Scenario> {
    scenarios![
        Anything auth::health_needs_no_login,
        Anything auth::logins_report_who_you_are,
        Anything auth::server_routes_are_for_admins,
        Anything auth::logins_for_another_host_are_refused,
        Anything auth::logins_for_another_path_are_refused,
        Anything auth::nonces_are_single_use_and_bound_to_a_key,
        Anything feeds::only_admins_create_feeds_for_themselves,
        Anything feeds::owners_edit_and_remove_feeds,
        Anything feeds::feeds_name_their_owner,
        Anything feeds::feeds_say_when_videos_were_uploaded,
        Anything feeds::feed_pictures,
        Anything videos::upload_list_edit_delete,
        Anything videos::thumbnails_can_be_set_later,
        Anything videos::interrupted_uploads_carry_on,
        Anything videos::uploads_in_parts_are_for_the_feeds_owner,
        Anything videos::bad_uploads_in_parts_are_refused,
        Anything videos::the_client_uploads_and_resumes,
        Anything videos::long_lists_come_in_pages,
        LargeUpload videos::large_videos_go_both_ways,
        NoTranscoding videos::without_transcoding_uploads_publish_as_they_are,
        Anything social::comments_are_signed_and_follow_renames,
        Anything social::replies_go_one_level_deep,
        Anything social::ratings_are_one_per_account,
        Anything social::comments_can_be_rated,
        Anything social::views_are_counted_without_a_login,
        Anything access::blocked_accounts_cant_interact_and_are_hidden,
        Anything access::private_feeds_are_for_members,
        Anything access::teasers_show_the_feed_but_not_the_videos,
        Transcoding access::scaled_video_follows_the_feeds_access_rules,
        Anything media::streams_support_seeking,
        Anything media::files_can_be_checked_without_fetching_them,
        Anything media::missing_things_are_not_found,
        Anything media::other_sites_can_show_what_viewers_see,
        Anything media::other_sites_cant_use_anything_else,
        Anything media::videos_can_be_saved,
        Transcoding media::uploads_are_converted_before_being_shown,
        Transcoding media::compatible_uploads_are_only_rewrapped,
        Transcoding media::unreadable_uploads_fail_when_converted,
        Transcoding media::scaled_versions_play_over_hls,
    ]
}
