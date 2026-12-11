//! Everything a host has to do, by layer of the spec. The ones in `viewing` need only a feed's address,
//! and cover every layer but management. The rest set up what they need over the management API, so
//! they're that layer's, whatever they go on to check. They're ported from `srv-daemon`'s API tests and `srv-mobile`'s
//! integration tests, minus what can't be seen from outside (files on disk, the worker's state).
use anyhow::Result;
use futures_util::future::BoxFuture;
use std::sync::Arc;

use crate::{harness::Ctx, subject::Subject};

mod access;
mod auth;
mod feeds;
pub mod media;
mod social;
mod videos;
mod viewing;

/// What a host has to be set up with for a scenario to apply.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Needs {
    Anything,
    Transcoding,
    NoTranscoding,
    LargeUpload,
}

/// A part of the spec that a host can offer. Only the first has to be.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, clap::ValueEnum)]
pub enum Layer {
    /// A feed, and videos that play
    Feed,
    /// Logging in, and feeds for members
    Accounts,
    /// Comments, ratings and views
    Interaction,
    /// Managing feeds and uploading videos
    Management,
}

impl Layer {
    pub const ALL: [Self; 4] = [Self::Feed, Self::Accounts, Self::Interaction, Self::Management];

    pub fn name(self) -> &'static str {
        match self {
            Self::Feed => "feed",
            Self::Accounts => "accounts",
            Self::Interaction => "interaction",
            Self::Management => "management",
        }
    }
}

pub enum Outcome {
    Checked,
    /// There's nothing to check, as the host doesn't have to offer this. Says what was missing.
    NotOffered(&'static str),
}

#[derive(Clone, Copy)]
pub enum Run {
    Managing(fn(Arc<Ctx>) -> BoxFuture<'static, Result<()>>),
    Viewing(fn(Arc<Subject>) -> BoxFuture<'static, Result<Outcome>>),
}

pub struct Scenario {
    pub layer: Layer,
    pub name: &'static str,
    pub needs: Needs,
    pub run: Run,
}

macro_rules! managing {
    ($($needs:ident $module:ident::$name:ident),+ $(,)?) => {
        vec![$(Scenario {
            layer: Layer::Management,
            name: concat!(stringify!($module), "::", stringify!($name)),
            needs: Needs::$needs,
            run: Run::Managing(|ctx| Box::pin($module::$name(ctx))),
        }),+]
    };
}

macro_rules! viewing {
    ($($layer:ident $name:ident),+ $(,)?) => {
        vec![$(Scenario {
            layer: Layer::$layer,
            name: concat!("viewing::", stringify!($name)),
            needs: Needs::Anything,
            run: Run::Viewing(|subject| Box::pin(viewing::$name(subject))),
        }),+]
    };
}

pub fn all() -> Vec<Scenario> {
    let mut all = viewing![
        Feed feed_follows_the_format,
        Feed videos_can_be_linked_to,
        Feed the_first_source_is_the_video,
        Feed scaled_sources_list_their_sizes,
        Feed other_sites_can_show_it,
        Accounts anyone_can_log_in,
        Accounts logins_cant_be_reused,
        Accounts members_feeds_are_for_members,
        Interaction comments_can_be_left_and_removed,
        Interaction ratings_can_be_set_and_cleared,
        Interaction views_can_be_counted,
    ];
    all.extend(managing![
        Anything auth::health_is_for_admins,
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
    ]);
    all
}
