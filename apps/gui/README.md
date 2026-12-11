# srv-gui

> [!NOTE]
> **Developer docs.** This is about how srv is built. If you just want to use it, see the [[for-users/README|user guide]].

The desktop app, built with `iced` for good performance on modest machines without being a web app. Video uses `iced_video_player`, which wraps GStreamer.

## Layout

```text
src/main.rs       the app: routes messages, chooses the layout
src/top_bar.rs    the mode switch and theme picker
src/theme.rs      the chosen theme, saved between runs
src/account.rs    the account panel and pages, in both modes
src/transfer.rs   moving to another device, a page of the account menu
src/ui.rs         shared widgets and helpers
src/watch/        watch mode
src/host/         host mode
```

Both modes stay alive when the other is showing, so an upload carries on while you watch.

## Structure
Each page is a file with its own `State`, `Message`, `update` and `view`, following the Elm pattern that iced uses. Messages a page can't handle itself are intercepted by its parent: for example `player::Message::Download` is handled in `watch/mod.rs`, which owns downloads.

### Watch mode (`src/watch/`)
`WatchMode` is a short navigation stack: home or Downloads or a feed, then a video. Back pops it. See [[Player]] for the player and video page.

### Host mode (`src/host/`)
Everything except starting and stopping a local server goes through `ApiClient`, so a remote host works exactly like a local one. `mod.rs` holds what pages share (connection, client, server status, feeds and the selected one).

## Icons
`fonts/icons.toml` lists the Lucide icons in use. `build.rs` generates `src/icon.rs` and a subset font from it, so add icons there and never edit those two by hand.

## Drawing pitfall
`iced`'s `qr_code` widget, which draws on a canvas, came out blank with the software renderer (`ICED_BACKEND=tiny-skia`). That's what's used on computers without a working graphics driver, so `transfer.rs` draws its code as a picture. Check anything else that uses a canvas with both.

## Layout pitfall
`iced`'s `grid(..).height(Fixed(n))` is the grid's **total** height, shared across rows, so cells squash as items wrap. `fluid(w)` also means a *maximum* cell width. Use `grid::aspect_ratio` with content that can shrink (feed cards), or a wrapping `row` when the content has a fixed size (Up next).
