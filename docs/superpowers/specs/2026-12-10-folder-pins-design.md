# Folder pins — design (2026-12-10)

## Intent

The maintainer wants to pin a folder so it sits at the top of the Sidebar, and
wants the pin to follow them to their other devices (Mac, S23 FE, Tab S7), the
way a note pin already does. They asked for it built directly, without
a design round ("ลงมือเลย ปักไว้บนสุดของ Sidebar"), so every call below is
the builder's and is marked as such.

## Goals / non-goals

- **Goal:** Pin / Unpin on a folder's menu; pinned folders shown in a
  "Pinned" group at the top of that account's folder tree, desktop and phone.
- **Goal:** the pin syncs between Jodd devices on every backend that has a
  place to keep it: Gmail, Local Folder, SSH.
- **Non-goal:** Apple Notes seeing it. Apple Notes has no folder pin, so there
  is nothing to round-trip to.
- **Non-goal:** iCloud and Outlook sync. iCloud has no Jodd-private store
  (`sidecars: false`, gotcha #23); Outlook shows Jodd only the Notes root
  (gotcha #12). On those two the pin works on the one device and says so.
- **Anti-goal:** anything Apple Notes can see or trip on. Nothing is written
  inside the Notes tree.

## Approaches considered

1. **One record per pinned folder, existence = pinned** (chosen). Same shape as
   the note pin: insert on pin, trash on unpin, prune on pull with the
   gotcha #35/#43 horizon. Two devices pinning different folders never
   collide.
2. One per-account document listing every pinned folder. One read per pull,
   but two devices editing it at once lose a pin (last writer wins) — the
   very class of bug #40 and #41 exist to stop.
3. Local only. Trivial, but not what was asked.

## Design (builder's calls)

**Storage on each backend** — a new `FolderPinStore` trait beside
`MetadataSidecar`, with defaults meaning "no store" so iCloud and Microsoft
need no code. Which key a backend uses is `backend::folder_pin_key(kind)`,
an exhaustive match with no wildcard arm (gotcha #18's rule):

| Backend | Record | Key |
|---|---|---|
| Gmail | a message in `meta_label`, Subject `___folder:<label_id>` | `label_id` — survives a rename, including Apple's |
| Local Folder | `.meta/<random>.folderpin`, body = folder path | path |
| SSH | `.jodd/folder-pins/<random>`, body = folder path | path |
| iCloud, Microsoft | none | — |

Older Jodd builds list the Gmail record as a note pin for a uuid
`folder:<id>`; no note has that uuid, and orphans are never trashed
(2026-11-12), so they ignore it harmlessly.

**SQLite** — migration 41 adds `pinned`, `pin_dirty`, `pin_remote_id`,
`pin_changed_at` to `folders`. A rename updates the row's path in place, so the
columns ride along; a rename of a pinned folder (or of its parent) also
re-dirties the pin, because on Local Folder/SSH the key is the path.

**Push** — the worker drains `pin_dirty` folder rows after the note pins. A
row waits while its folder is `dirty_new` or `deleted_pending`, and on Gmail
until it has a `label_id`. No store → clear `pin_dirty` (the pin stays local).
A `Permanent` refusal clears `pin_dirty` and logs: the pin stays on this
device and is not retried every tick (gotcha #14's "stop retrying"). Both
directions read the listing first: a pin adopts a record another device
already wrote for the folder rather than adding a second, and an unpin removes
**every** record naming the folder plus the one this device knows of (after a
rename that one names the old path). An unpin whose remove fails transiently
is retried — a record left behind would pin the folder again on the next
listing, everywhere. Deleting a folder removes its pin record best-effort
before the row is dropped.

**Pull** — `list_notes` and `sync_pin_state` (cold start, reactivation) read
the records and apply them: set `pinned` on the matching row, clear `pinned`
on clean rows absent from the listing — both only outside the 10-minute
horizon of a local pin change (gotcha #35/#43). `Ok(None)` or `Err` prunes
nothing. A record whose folder this device has no row for is left alone.

**Not in the pending-push counts.** Account removal does not wait on a folder
pin: losing one unsent folder pin of an account being removed costs nothing,
and a pin waiting on a blocked folder would otherwise wedge Draining
(gotcha #2).

**Frontend** — `list_pinned_folders` (paths) is read with `list_folders` in
`refreshFolders`; `set_folder_pin` is optimistic with rollback (local-first
doctrine). The Notes root cannot be pinned. On iCloud/Outlook the menu item
reads "Pin folder on this device".

**The Pinned section** (follow-up, 2026-12-10, after the first device pass):
each account's Pinned section lists its pinned folders, then its pinned notes
(newest first, from `$notes`; a note opens through App's `jodd:open-note`
route). Both are shortcuts: the folder stays in the tree, the note at the top
of its folder's list. The section folds per account, remembered per device
(`jodd.sidebar.pinnedCollapsed`), and folded it shows how many rows it hides.
A **Folders** label follows it where the tree starts, desktop as on the phone,
and on the Midnight Line look the section is off the account's line — on the
Tab S7 a pinned folder drawn as a station read as the account's first folder.

## Known limits

- Two devices pinning the same folder in the same few seconds (before either
  push lists the other's record) still write two records. Harmless while
  pinned, and an unpin removes both.
- A Local Folder/SSH folder renamed outside Jodd loses its pin.
