//! A video's views, likes/dislikes and comments. Reading needs no account; rating and
//! commenting use the active one, signed (see `srv_core::api::social`).
use iced::{
    Alignment::Center,
    Element,
    Length::Fill,
    Task,
    widget::{button, column, container, row, space, text, text_input},
};
use srv_core::{
    account::{self, Account},
    api::{
        ApiClient,
        social::{self, Comment, MAX_COMMENT_CHARS, RatingSummary, Views, Vote},
    },
    feed::VideoPost,
};
use std::collections::{HashMap, HashSet};

use super::Message as WatchMessage;
use crate::{icon, ui};

/// One logged-in client per host, so each host is logged in to once per account.
#[derive(Debug, Default)]
pub struct Clients {
    account: Option<Account>,
    by_host: HashMap<String, ApiClient>,
}

impl Clients {
    pub fn account(&self) -> Option<&Account> {
        self.account.as_ref()
    }

    pub fn set_account(&mut self, account: Option<Account>) {
        self.account = account;
        self.by_host.clear();
    }

    /// A client for the host serving `url`, or `None` without an account.
    fn get(&mut self, url: &str) -> Option<Result<ApiClient, String>> {
        let account = self.account.clone()?;
        let fresh = match ApiClient::for_url(url, account) {
            Ok(client) => client,
            Err(e) => return Some(Err(e.to_string())),
        };
        let client = self.by_host.entry(fresh.base_url().to_string()).or_insert(fresh);
        Some(Ok(client.clone()))
    }
}

#[derive(Debug)]
pub struct State {
    /// The post's guid, which signatures name.
    video: String,
    comments_url: Option<String>,
    rating_url: Option<String>,
    views_url: Option<String>,
    /// Fingerprint of the feed's owner, who may delete any comment.
    owner: Option<String>,
    views: Option<u64>,
    rating: Option<RatingSummary>,
    rating_busy: bool,
    comments: Option<Result<Vec<Comment>, String>>,
    /// Comments whose rating is being saved.
    rating_comments: HashSet<String>,
    draft: String,
    posting: bool,
    /// The thread (top-level comment id) being replied to, and the reply so far.
    replying_to: Option<String>,
    reply_draft: String,
    posting_reply: bool,
    error: Option<String>,
}

#[derive(Debug, Clone)]
pub enum Message {
    Views(Result<Views, String>),
    Rating(Result<RatingSummary, String>),
    Comments(Result<Vec<Comment>, String>),
    Vote(Vote),
    Rated { previous: RatingSummary, result: Result<RatingSummary, String> },
    VoteComment(String, Vote),
    CommentRated { id: String, previous: RatingSummary, result: Result<RatingSummary, String> },
    Draft(String),
    Post,
    /// Opens the reply box for a thread, by its top-level comment's id.
    Reply(String),
    CancelReply,
    ReplyDraft(String),
    PostReply,
    Posted { reply: bool, result: Result<Comment, String> },
    Delete(String),
    Deleted(String, Result<(), String>),
    DismissError,
}

fn wrap(msg: Message) -> WatchMessage {
    WatchMessage::Social(msg)
}

fn plural(n: u64, one: &str) -> String {
    if n == 1 { format!("1 {one}") } else { format!("{n} {one}s") }
}

impl State {
    /// `None` for posts that don't link to a host's social routes (or have no guid to sign).
    pub fn new(post: &VideoPost, owner: Option<String>) -> Option<Self> {
        let video = post.guid.clone()?;
        if post.comment_url.is_none() && post.rating_url.is_none() && post.views_url.is_none() {
            return None;
        }
        Some(Self {
            video,
            comments_url: post.comment_url.clone(),
            rating_url: post.rating_url.clone(),
            views_url: post.views_url.clone(),
            owner,
            views: None,
            rating: None,
            rating_busy: false,
            comments: None,
            rating_comments: HashSet::new(),
            draft: String::new(),
            posting: false,
            replying_to: None,
            reply_draft: String::new(),
            posting_reply: false,
            error: None,
        })
    }

    /// Counts this view, and loads the rating and comments.
    pub fn open(&mut self, clients: &mut Clients) -> Task<Message> {
        let mut tasks = vec![self.reload(clients)];
        if let Some(url) = self.views_url.clone() {
            tasks.push(Task::perform(async move { social::record_view(&url).await.map_err(|e| e.to_string()) }, Message::Views));
        }
        Task::batch(tasks)
    }

    /// Reloads the ratings and comments, e.g. after switching accounts, so yours are shown.
    pub fn reload(&mut self, clients: &mut Clients) -> Task<Message> {
        Task::batch([self.load_rating(clients), self.load_comments(clients)])
    }

    /// The comments, with your rating of each if you're using an account.
    fn load_comments(&mut self, clients: &mut Clients) -> Task<Message> {
        let Some(url) = self.comments_url.clone() else { return Task::none() };
        match clients.get(&url) {
            Some(Ok(client)) => {
                Task::perform(async move { client.my_comments(&url).await.map_err(|e| e.to_string()) }, Message::Comments)
            }
            Some(Err(e)) => {
                self.error = Some(e);
                Task::none()
            }
            None => Task::perform(async move { social::fetch_comments(&url).await.map_err(|e| e.to_string()) }, Message::Comments),
        }
    }

    fn comment_mut(&mut self, id: &str) -> Option<&mut Comment> {
        match &mut self.comments {
            Some(Ok(comments)) => comments.iter_mut().find(|c| c.id == id),
            _ => None,
        }
    }

    /// The likes and dislikes, with yours selected if you're using an account.
    pub fn load_rating(&mut self, clients: &mut Clients) -> Task<Message> {
        let Some(url) = self.rating_url.clone() else { return Task::none() };
        match clients.get(&url) {
            Some(Ok(client)) => {
                Task::perform(async move { client.my_rating(&url).await.map_err(|e| e.to_string()) }, Message::Rating)
            }
            Some(Err(e)) => {
                self.error = Some(e);
                Task::none()
            }
            None => Task::perform(async move { social::fetch_rating(&url).await.map_err(|e| e.to_string()) }, Message::Rating),
        }
    }

    pub fn update(&mut self, msg: Message, clients: &mut Clients) -> Task<Message> {
        match msg {
            Message::Views(Ok(views)) => self.views = Some(views.views),
            Message::Views(Err(_)) => {} // not worth interrupting anyone over
            Message::Rating(Ok(rating)) => self.rating = Some(rating),
            Message::Rating(Err(e)) => self.error = Some(format!("Couldn't load ratings: {e}")),
            Message::Comments(result) => self.comments = Some(result),
            Message::Vote(clicked) => {
                let (Some(url), Some(previous)) = (self.rating_url.clone(), self.rating.clone()) else {
                    return Task::none();
                };
                if self.rating_busy {
                    return Task::none();
                }
                let client = match clients.get(&url) {
                    Some(Ok(client)) => client,
                    Some(Err(e)) => {
                        self.error = Some(e);
                        return Task::none();
                    }
                    None => return Task::none(),
                };
                // Clicking your current choice clears it.
                let vote = (previous.mine != Some(clicked)).then_some(clicked);
                self.rating = Some(apply_vote(&previous, vote));
                self.rating_busy = true;
                let video = self.video.clone();
                return Task::perform(
                    async move { client.rate(&url, &video, vote).await.map_err(|e| e.to_string()) },
                    move |result| Message::Rated { previous: previous.clone(), result },
                );
            }
            Message::Rated { previous, result } => {
                self.rating_busy = false;
                match result {
                    Ok(rating) => self.rating = Some(rating),
                    Err(e) => {
                        self.rating = Some(previous);
                        self.error = Some(format!("Couldn't save your rating: {e}"));
                    }
                }
            }
            Message::VoteComment(id, clicked) => {
                let Some(url) = self.comments_url.clone() else { return Task::none() };
                if self.rating_comments.contains(&id) {
                    return Task::none();
                }
                let client = match clients.get(&url) {
                    Some(Ok(client)) => client,
                    Some(Err(e)) => {
                        self.error = Some(e);
                        return Task::none();
                    }
                    None => return Task::none(),
                };
                let Some(comment) = self.comment_mut(&id) else { return Task::none() };
                let previous = comment.rating.clone();
                let vote = (previous.mine != Some(clicked)).then_some(clicked);
                comment.rating = apply_vote(&previous, vote);
                self.rating_comments.insert(id.clone());
                return Task::perform(
                    {
                        let id = id.clone();
                        async move { client.rate_comment(&id, vote).await.map_err(|e| e.to_string()) }
                    },
                    move |result| Message::CommentRated { id: id.clone(), previous: previous.clone(), result },
                );
            }
            Message::CommentRated { id, previous, result } => {
                self.rating_comments.remove(&id);
                let failed = result.as_ref().err().cloned();
                if let Some(comment) = self.comment_mut(&id) {
                    comment.rating = result.unwrap_or(previous);
                }
                if let Some(e) = failed {
                    self.error = Some(format!("Couldn't save your rating: {e}"));
                }
            }
            Message::Draft(v) => self.draft = v,
            Message::Post => {
                if self.posting {
                    return Task::none();
                }
                let body = self.draft.trim().to_string();
                return self.post(clients, None, body, false);
            }
            Message::Reply(thread) => {
                self.replying_to = Some(thread);
                self.reply_draft.clear();
            }
            Message::CancelReply => {
                self.replying_to = None;
                self.reply_draft.clear();
            }
            Message::ReplyDraft(v) => self.reply_draft = v,
            Message::PostReply => {
                let Some(thread) = self.replying_to.clone() else { return Task::none() };
                if self.posting_reply {
                    return Task::none();
                }
                let body = self.reply_draft.trim().to_string();
                return self.post(clients, Some(thread), body, true);
            }
            Message::Posted { reply, result } => {
                if reply {
                    self.posting_reply = false;
                } else {
                    self.posting = false;
                }
                match result {
                    Ok(comment) => {
                        if reply {
                            self.replying_to = None;
                            self.reply_draft.clear();
                        } else {
                            self.draft.clear();
                        }
                        match &mut self.comments {
                            Some(Ok(comments)) => insert_comment(comments, comment),
                            _ => self.comments = Some(Ok(vec![comment])),
                        }
                    }
                    Err(e) => {
                        let what = if reply { "reply" } else { "comment" };
                        self.error = Some(format!("Couldn't post your {what}: {e}"));
                    }
                }
            }
            Message::Delete(id) => {
                let Some(url) = self.comments_url.clone() else { return Task::none() };
                let Some(Ok(client)) = clients.get(&url) else { return Task::none() };
                return Task::perform(
                    async move {
                        let result = client.delete_comment(&id).await.map_err(|e| e.to_string());
                        (id, result)
                    },
                    |(id, result)| Message::Deleted(id, result),
                );
            }
            Message::Deleted(id, Ok(())) => {
                // A thread's replies go with it.
                if let Some(Ok(comments)) = &mut self.comments {
                    comments.retain(|c| c.id != id && c.parent.as_deref() != Some(id.as_str()));
                }
                if self.replying_to.as_deref() == Some(id.as_str()) {
                    self.replying_to = None;
                }
            }
            Message::Deleted(_, Err(e)) => self.error = Some(format!("Couldn't delete the comment: {e}")),
            Message::DismissError => self.error = None,
        }
        Task::none()
    }

    /// Posts `body` as a new comment, or a reply to the thread `parent`.
    fn post(&mut self, clients: &mut Clients, parent: Option<String>, body: String, reply: bool) -> Task<Message> {
        let Some(url) = self.comments_url.clone() else { return Task::none() };
        if body.is_empty() || body.chars().count() > MAX_COMMENT_CHARS {
            return Task::none();
        }
        let client = match clients.get(&url) {
            Some(Ok(client)) => client,
            Some(Err(e)) => {
                self.error = Some(e);
                return Task::none();
            }
            None => return Task::none(),
        };
        if reply {
            self.posting_reply = true;
        } else {
            self.posting = true;
        }
        let video = self.video.clone();
        Task::perform(
            async move { client.post_comment(&url, &video, parent.as_deref(), &body).await.map_err(|e| e.to_string()) },
            move |result| Message::Posted { reply, result },
        )
    }

    /// "N views", for under the title.
    pub fn views_label(&self) -> Option<String> {
        self.views.map(|n| plural(n, "view"))
    }

    /// The like and dislike buttons. Without an account they open the account menu.
    pub fn rating_buttons(&self, account: Option<&Account>) -> Option<Element<'_, WatchMessage>> {
        self.rating_url.as_ref()?;
        let rating = self.rating.clone().unwrap_or_default();
        let ready = self.rating.is_some() && !self.rating_busy;
        Some(vote_buttons(&rating, account.is_some(), ready, 16, |vote| wrap(Message::Vote(vote))))
    }

    /// Errors, the comment box and the comments.
    pub fn view(&self, account: Option<&Account>) -> Element<'_, WatchMessage> {
        let mut section = column![].spacing(ui::SPACING);
        if let Some(e) = &self.error {
            section = section.push(ui::error_banner(e, wrap(Message::DismissError)));
        }
        if self.comments_url.is_none() {
            return section.into();
        }

        let heading = match &self.comments {
            Some(Ok(comments)) => format!("Comments ({})", comments.len()),
            _ => "Comments".into(),
        };
        section = section.push(row![ui::glyph(icon::message()), text(heading).size(18)].spacing(8).align_y(Center));
        section = section.push(self.compose(account));

        match &self.comments {
            None => section = section.push(ui::subtle("Loading comments…")),
            Some(Err(e)) => section = section.push(ui::notice(icon::alert(), format!("Couldn't load comments: {e}"))),
            Some(Ok(comments)) if comments.is_empty() => section = section.push(ui::subtle("No comments yet")),
            Some(Ok(comments)) => {
                let me = account.map(Account::fingerprint);
                let moderator = me.is_some() && me == self.owner;
                let mut iter = comments.iter().peekable();
                while let Some(c) = iter.next() {
                    let can_delete = moderator || me.as_deref() == Some(c.author.as_str());
                    let ready = !self.rating_comments.contains(&c.id);
                    let row = comment(c, can_delete, account.is_some(), ready);
                    section = section.push(if c.parent.is_some() { indent(row) } else { row });

                    // The reply box goes at the end of its thread.
                    let thread = c.parent.as_deref().unwrap_or(&c.id);
                    let thread_ends = iter.peek().is_none_or(|next| next.parent.as_deref() != Some(thread));
                    if thread_ends && self.replying_to.as_deref() == Some(thread) {
                        section = section.push(indent(self.reply_box()));
                    }
                }
            }
        }
        section.into()
    }

    fn reply_box(&self) -> Element<'_, WatchMessage> {
        let length = self.reply_draft.trim().chars().count();
        let can_post = length > 0 && length <= MAX_COMMENT_CHARS && !self.posting_reply;
        let post = can_post.then_some(wrap(Message::PostReply));
        row![
            text_input("Write a reply…", &self.reply_draft)
                .on_input(|v| wrap(Message::ReplyDraft(v)))
                .on_submit_maybe(post.clone())
                .width(Fill),
            button(text(if self.posting_reply { "Replying…" } else { "Reply" })).style(button::primary).on_press_maybe(post),
            button(text("Cancel")).style(button::text).on_press(wrap(Message::CancelReply)),
        ]
        .spacing(8)
        .into()
    }

    fn compose(&self, account: Option<&Account>) -> Element<'_, WatchMessage> {
        let Some(account) = account else {
            return ui::icon_button(icon::user(), "Choose an account to comment", Some(WatchMessage::NeedAccount))
                .style(button::secondary)
                .into();
        };
        let length = self.draft.trim().chars().count();
        let can_post = length > 0 && length <= MAX_COMMENT_CHARS && !self.posting;
        let post = can_post.then_some(wrap(Message::Post));
        let mut hint = format!("Commenting as {}", account.display_name());
        if length > MAX_COMMENT_CHARS * 9 / 10 {
            hint.push_str(&format!("  ·  {length}/{MAX_COMMENT_CHARS}"));
        }
        column![
            row![
                text_input("Add a comment…", &self.draft)
                    .on_input(|v| wrap(Message::Draft(v)))
                    .on_submit_maybe(post.clone())
                    .width(Fill),
                button(text(if self.posting { "Posting…" } else { "Post" })).style(button::primary).on_press_maybe(post),
            ]
            .spacing(8),
            ui::subtle(hint),
        ]
        .spacing(4)
        .into()
    }
}

/// Adds a just-posted comment where the host would list it: a new thread first, a reply at the
/// end of its thread.
fn insert_comment(comments: &mut Vec<Comment>, comment: Comment) {
    // The host now shows this name on all of the author's comments.
    for c in comments.iter_mut().filter(|c| c.author == comment.author) {
        c.name = comment.name.clone();
    }
    let at = match comment.parent.as_deref() {
        None => 0,
        Some(thread) => comments
            .iter()
            .rposition(|c| c.id == thread || c.parent.as_deref() == Some(thread))
            .map_or(comments.len(), |i| i + 1),
    };
    comments.insert(at, comment);
}

fn indent(content: Element<'_, WatchMessage>) -> Element<'_, WatchMessage> {
    container(content).padding(iced::padding::left(28)).width(Fill).into()
}

/// `previous` with your rating changed to `vote`, shown while the host confirms it.
fn apply_vote(previous: &RatingSummary, vote: Option<Vote>) -> RatingSummary {
    fn count(s: &mut RatingSummary, v: Vote) -> &mut u64 {
        match v {
            Vote::Like => &mut s.likes,
            Vote::Dislike => &mut s.dislikes,
        }
    }
    let mut next = previous.clone();
    if let Some(old) = previous.mine {
        let c = count(&mut next, old);
        *c = c.saturating_sub(1);
    }
    if let Some(new) = vote {
        *count(&mut next, new) += 1;
    }
    next.mine = vote;
    next
}

/// Like and dislike buttons with separate counts, your choice highlighted. Without an account
/// they open the account menu instead.
fn vote_buttons<'a>(
    rating: &RatingSummary,
    has_account: bool,
    ready: bool,
    size: u32,
    on_vote: impl Fn(Vote) -> WatchMessage,
) -> Element<'a, WatchMessage> {
    let vote_button = |glyph, count: u64, vote| {
        let on_press = if has_account { ready.then(|| on_vote(vote)) } else { Some(WatchMessage::NeedAccount) };
        let style = if rating.mine == Some(vote) { button::primary } else { button::secondary };
        button(row![ui::glyph(glyph).size(size), text(count).size(size - 2)].spacing(6).align_y(Center))
            .padding([size as f32 / 4.0, size as f32 / 2.0])
            .style(style)
            .on_press_maybe(on_press)
    };
    row![
        vote_button(icon::thumbs_up(), rating.likes, Vote::Like),
        vote_button(icon::thumbs_down(), rating.dislikes, Vote::Dislike),
    ]
    .spacing(6)
    .into()
}

fn comment(c: &Comment, can_delete: bool, has_account: bool, ready: bool) -> Element<'_, WatchMessage> {
    // Replies are one level deep: replying to a reply continues its thread.
    let thread = c.parent.clone().unwrap_or_else(|| c.id.clone());
    let reply = button(text("Reply").size(13))
        .style(button::text)
        .padding([2, 6])
        .on_press(if has_account { wrap(Message::Reply(thread)) } else { WatchMessage::NeedAccount });
    let mut header = row![
        text(&c.name).size(14),
        ui::subtle(account::short_fingerprint(&c.author)),
        ui::subtle(ui::date(c.created_at)),
        space().width(Fill),
    ]
    .spacing(8)
    .align_y(Center);
    if can_delete {
        header = header.push(
            button(ui::glyph(icon::trash()).size(13)).style(button::text).padding(2).on_press(wrap(Message::Delete(c.id.clone()))),
        );
    }
    let votes = vote_buttons(&c.rating, has_account, ready, 13, |vote| wrap(Message::VoteComment(c.id.clone(), vote)));
    let actions = row![votes, reply].spacing(6).align_y(Center);
    container(column![header, text(&c.body), actions].spacing(6)).padding([6, 0]).width(Fill).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample(id: &str, parent: Option<&str>) -> Comment {
        Comment {
            id: id.into(),
            video: "v".into(),
            parent: parent.map(Into::into),
            author: id.into(),
            name: id.into(),
            signed_name: id.into(),
            body: String::new(),
            created_at: 0,
            audience: String::new(),
            public_key: String::new(),
            signature: String::new(),
            rating: RatingSummary::default(),
        }
    }

    #[test]
    fn new_comments_go_where_the_host_lists_them() {
        let mut comments = vec![sample("a", None), sample("a1", Some("a")), sample("b", None)];
        insert_comment(&mut comments, sample("a2", Some("a")));
        insert_comment(&mut comments, sample("b1", Some("b")));
        insert_comment(&mut comments, sample("c", None));
        let ids: Vec<_> = comments.iter().map(|c| c.id.as_str()).collect();
        assert_eq!(ids, ["c", "a", "a1", "a2", "b", "b1"]);
    }

    #[test]
    fn votes_move_between_counts() {
        let none = RatingSummary { likes: 3, dislikes: 1, mine: None };
        let liked = apply_vote(&none, Some(Vote::Like));
        assert_eq!((liked.likes, liked.dislikes, liked.mine), (4, 1, Some(Vote::Like)));
        let disliked = apply_vote(&liked, Some(Vote::Dislike));
        assert_eq!((disliked.likes, disliked.dislikes), (3, 2));
        let cleared = apply_vote(&disliked, None);
        assert_eq!((cleared.likes, cleared.dislikes, cleared.mine), (3, 1, None));
    }
}
