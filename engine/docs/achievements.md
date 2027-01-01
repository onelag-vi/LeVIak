# Achievements

The program keeps the title's 54 achievements (1000 gamerscore) on your PC and
shows them on a page of their own, opened from the title's pause menu.

## How they unlock

The title counts how far each achievement is. The program looks at the one
function that stores a new count: the achievement's number and its percent. It
changes nothing in the game. A first unlock shows a notice with the name and the
gamerscore. Progress on locked ones is kept as well.

Progress is saved to `progress.txt` in the `Achievements` folder
(`%LEVIAK_HOME%\Achievements`, else `%LOCALAPPDATA%\leviak\Achievements`), one line
per achievement: `id percent unlock-time` (Unix seconds, 0 while locked). Delete
the file to start again. A damaged line is skipped, not the whole file.

`LEVIAK_ACHIEVEMENTS=0` turns the whole feature off from the next start.

Progress is saved to `Achievements\progress.txt` in the program's folder
(`LEVIAK_HOME`, else `%LOCALAPPDATA%\leviak`), one line per achievement:
`id percent unlock-time` (Unix seconds, 0 while locked). Delete the file to start
again. A damaged line is skipped, not the whole file.

Up to v2026.12.28.01 it was always in `%LOCALAPPDATA%\leviak`. With another Darner
folder, what lies there is taken over at each start and left where it is, so to
start again delete that file too.

## The pause menu

The title's pause menu gets three more entries before Settings: **Achievements**,
**Leviak menu** and **Quit game**. `LEVIAK_PAUSE_ENTRIES=0` leaves it as it is, and
so does a program that is not the expected one.

## The page

Tabs for all, unlocked, locked, pinned and rare (under 10% of players); eight a
page; on the right the chosen one with its picture, gamerscore, share of players
and unlock date or percent.

| Action | Controller | Keyboard |
|---|---|---|
| Move | D-pad or left stick | Up / Down |
| Page | D-pad left / right | Left / Right |
| Filter tab | LB / RB | Q / E |
| Order | X (Square) | Space |
| Pin or unpin | A | Enter |
| Back | B | Esc or Backspace |

The shares are fixed numbers (`crates/leviak-hle/src/achievements/rarity.rs`);
nothing is looked up online. Pins are kept in `pinned-achievements.txt`.

While the page is open, the title gets no input. Pins are kept in
`Achievements\pinned-achievements.txt` in the program's folder.

## Languages

Names, descriptions and the page's texts are in English, Spanish, French, German,
Italian, Polish, Brazilian Portuguese, Russian, Turkish, Czech, Simplified and
Traditional Chinese (`achievements.*` in `locales/*.json`).

- Page and notices: the language chosen in F1 or with `LEVIAK_LANGUAGE`; without
  a choice, the game's (`LEVIAK_GAME_LANGUAGE`, else that of Windows).
- Pause menu entries: the game's language, because the game draws them.
- A language without texts falls back to the menu's language, then English.

## Pictures

`icons\1.png` to `icons\54.png` in the `Achievements` folder, and
`background.png` beside them. A build made with `LEVIAK_EMBED_ACH_ICONS_DIR` has
them inside and writes the icons to that folder once (128 x 128), for the
launcher; files already there are left alone. A missing picture is drawn as a
simple mark.

## The launcher's file: `catalog.json`

Written beside `progress.txt` at the start, when progress changes and when the
language is changed, only if its content differs, through `catalog.json.tmp` and
a rename. UTF-8, well under 512 KB. The program never reads it back. It holds no
paths and nothing about the player. If it cannot be written, the game goes on.

```json
{"schema":1,"version":1,"language":"es","achievements":[
{"id":1,"points":5,"share":9952,"secret":false,"unlocked":true,"unlocked_at":1800000000,"progress":100,"image":"icons/1.png","name":{"en":"Like paradise","es":"Como en el paraíso"},"desc":{"en":"Complete the mission “Big Catch”.","es":"Completa la misión «Big Catch»."}}
]}
```

(`name` and `desc` have all twelve languages: `en`, `cs`, `de`, `es`, `fr`, `it`,
`pl`, `pt-BR`, `ru`, `tr`, `zh-CN`, `zh-TW`.)

| Field | Meaning |
|---|---|
| `schema`, `version` | 1 |
| `language` | the language the page is shown in |
| `id` | 1 to 54 |
| `points` | gamerscore |
| `share` | players who have it, in hundredths of a percent (9952 = 99.52%) |
| `secret` | the title does not say how it is come by (46 to 49); a reader hides it until unlocked |
| `unlocked`, `unlocked_at` | got, and when (Unix seconds, or `null`) |
| `progress` | percent, 0 to 100 |
| `image` | path inside the folder, or `null` when there is no file |
