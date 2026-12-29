# Round 3: designed from USER-STORIES.md

Scene `ss/examples/sherpa-design-r3`. Stills in `stills/r3/`, compare sheets in `contact/*-r3-compare.png` (r2 vs r3).
Base: r2 main panel, r1 Settings structure (sidebar, five sections, form rows), r2 ring / speak-up menu and status, with Zach's five answers applied.
Every element in `index.tsx` carries a `data-story` attribute naming the story numbers below. Story numbers are those in `/workspace/sherpa-design/USER-STORIES.md`.

## Rules applied
- All copy in a new or revised mock is written with `sherpa-ui-copy`.
- Only "Sherpa". Peer copy: useful tool for any experience level — no condescending product phrasing. No task manager: "Your place" is one editable line.
- Colour is a signal: amber = you (your turns and a live mic); blue = Sherpa (its turns, line refs, the ring, selected states); red = a blocking OS hook Sherpa cannot run without. Everything else is neutral. No red/green in the diff.
- **Dashed key chip = build shortcut.** The chips label shortcuts that ship in the build: `↵` Show line, `esc` Dismiss / Decline, `⌘↵` Allow, hold `Right ⌥` to talk (stored default). Each still that shows one carries "Dashed keys label the build shortcuts." The ladder's 1/2/3 and ⌘⇧A from r2 are gone.
- Icons are only kept where a story needs the symbol (see "Icons").
- Dark is primary. One light portrait (`portrait-light.png`). Inter stands in for SF Pro (Linux box); the detector's "overused font" flag is accepted for that reason.

## Element → story map

### Portrait (`portrait`, `portrait-light`)
| Element | Story | Tier | Note |
|---|---|---|---|
| Status mark + label ("Watching Zed") in the titlebar | 2, 8, 1 | Always visible | No separate status row |
| Pause button (pause glyph) | 8 | Always visible | Same glyph as the "Paused" status mark |
| Settings button (gear) | 1, 7, 11 | Always visible | |
| "Your place" label + one editable line | 6 | Always visible | Dotted underline = editable. No pencil, no "inferred" badge (cut). Empty state would show the quiet "What are you working on?" in this slot |
| "N earlier" / "Show less" disclosure | 10 | On demand | Same x/y and hit target; `>` expands, `v` collapses |
| Last 2–3 turns as one-liners (You amber, Sherpa blue) | 10 | Always visible | No timestamps, no route-line spine (cut) |
| Open comment: author, tag, `day07.ml:8`, text | 4, 5 | Always visible when present | The only expanded row; replaces r1/r2's focal card |
| Tag "Mistake ▾" | 4, 7 | Always visible on a proactive comment | Says why Sherpa spoke; opens the ladder menu (see ring) |
| Show line `↵` | 5 | On the current comment | Ring + editor jump |
| Dismiss `esc` | 5 | On the current comment | |
| Composer "Ask Sherpa" | 3 | Always visible | Typed; no Mic button |
| "Hold Right ⌥ to talk" hint | 3 | Always visible, 11px | On-device hold-to-talk entry point |
| Reply-mode chips on portrait | 11 | Removed | Settings → Replies only (Zach) |

### Write-with-permission (`portrait-edit`)
| Element | Story | Tier | Note |
|---|---|---|---|
| Your turn "Can you fix that?" | 9 | Thread | Edits are asked for, not volunteered |
| Tag "Edit request" + ref | 9, 5 | On the open row | No ▾: this is not an interrupt |
| One-sentence rationale + "edits line 8 only" | 9 | On the open row | Scope stated before Allow |
| Two-line diff (− struck, + plain) | 9 | On the open row | Neutral, no red/green |
| Allow `⌘↵` (filled), Decline `esc` | 9 | On the open row | Nothing is written before Allow |
| Show line | 5, 9 | On the open row | Looks first, then allows |

### Listening (`portrait-listening`, added; not in the original surface list)
| Element | Story | Tier | Note |
|---|---|---|---|
| "Listening" status with three amber bars | 3, 2 | Always visible | A live mic must be visible; amber = you speaking |
| Composer in listening state: live words + "Release to send" | 3 | Replaces the composer while held | Text stays the output; no TTS |

### Ring / pointer (`ring`)
| Element | Story | Tier | Note |
|---|---|---|---|
| Ring on line 8 + dashed tether to the comment | 4, 5 | Transient on the editor | Blue = Sherpa |
| Editor current-line tint, cursor at "Ln 8, Col 20", "moved from Ln 13" in the editor's status bar | 5 | On the editor | This is how the jump is visible |
| Comment: author, "Mistake ▾", ref, text | 4, 5 | | |
| Show line (pressed, with check) + Dismiss | 5 | On the comment | |
| "Ring shown and cursor moved to line 8 (was line 13)" | 5 | One muted line | Sherpa says what it did to the editor |
| Interrupt menu "Sherpa speaks up": three levels, one check | 7, 4 | Menu from the tag | No 1/2/3 keys (cut) |

### Status (`status`)
| Element | Story | Tier | Note |
|---|---|---|---|
| Seven states: Idle, Watching, Thinking, Listening, Paused, Needs Screen Recording, Fix Screen Recording | 1, 2, 3, 8 | Titlebar / banner | Screen Recording missing or mismatched uses the same top banner as the other hooks |
| Red blocking banner under the titlebar for Screen Recording, Input Monitoring, and Accessibility | 1 | Portrait | Full width; pushes place and thread down; error icon; combined IM+AX opens Apps & Access |
| "Open System Settings" on the banner while a required hook is blocked | 1 | Always visible while blocked | |

### Settings (`settings`, `-apps`, `-access`, `-input`, `-window`; r1 sidebar, five sections)
| Element | Story | Tier | Note |
|---|---|---|---|
| Sidebar: Replies, Apps, Access, Input, Window (text only) | 1, 7, 11 | Settings | No nav icons (cut). Amber dot on Access = needs attention |
| Privacy line in the sidebar foot | 1, 8 | Settings | "Sherpa only captures allowed editors, and never while paused." |
| Replies · Mode (Explain as we go / Just the answer) + one line each | 11 | Settings | Only place for reply modes |
| Replies · "Sherpa speaks up" ladder, "Each level includes the ones above. Ask Sherpa always works." | 7 | Settings | Radio, current level filled |
| Apps · six default editors, remove ✕, Add frontmost app, Reset to the six editors | 1 | Settings | Names are the build's six. No ⌘⇧A |
| Access · API key (masked) + Replace / Clear | 1 | Settings | "Saved to Keychain. Never logged." |
| Access · Screen Recording Allowed + Recheck | 1, 2 | Settings | |
| Access · Microphone "Not allowed" + Open System Settings + breadcrumb | 1, 3 | Settings | Row returns because voice is mocked; labeled "Needed for hold to talk." |
| Input · Voice + typing / Typing only | 3 | Settings | Build's `InputModality` |
| Input · Hold to talk `Right ⌥` | 3 | Settings | Labeled "On-device. Stays on this Mac." (PR3 voice) |
| Window · Always on top, four corners | — | Settings | Comfort, no core story (build has both) |
| General · Debug toggle (off) | — | Settings | Opt-in live pipeline strip. Neutral chrome. |
| Portrait debug strip | — | On demand | Collapsible; focused app, interrupt, events, window, gate, last judge. Hidden unless Debug is on. |

## Icons (each earns its place)
- **Pause** (two bars) — the Pause control and the Paused status, same glyph.
- **Gear** — Settings entry, universal.
- **Chevron right** — "N earlier" expands. **Chevron down** (12px) — "Show less" collapses history. **Chevron down** (10px) — the tag opens a menu.
- **Check** — the current level in the menu; "done" on Show line; Screen Recording allowed.
- **✕** — remove an allowed app. **+** — add the frontmost app.
- **Status marks** (own set, none copied from Linear): hollow dot = idle; filled blue dot = watching; dot with halo = thinking; three bars = a live mic; pause bars = paused.
- **Error icon** — Lucide CircleAlert at the leading edge of the blocking banner, sized to the 13px banner text.
- Dropped from r2: dashed/half/arc Linear status glyphs, the pencil, route-line nodes, nav icons.

## Space decisions
- Titlebar still carries status, Pause and Settings (3 items, one row, no status row). Title sits 12px after the traffic lights.
- "Your place" is one 32px row with a label instead of a badge plus a pencil.
- History is 2–3 one-line turns (30px each) plus a disclosure row; timestamps and the spine are gone, and the open comment is the only expanded row.
- Hold-to-talk costs one 11px phrase inside the composer; listening reuses the composer's space.
- The edit request grows the open row by one diff block (~50px) and a button row; nothing else on the panel moves.
- Settings is r1's sidebar form. Each pane is short; Input and Window are intentionally small and are not padded.

## Not shown / state notes
- "Your place" empty state ("What are you working on?") and a paused composer are states of the same elements; not filmed.
- Decline leaves nothing (no Declined row). **Applied** is mocked (`portrait-applied`) after Allow: “Applied to line 8” + Undo.

## Gate and lint notes (`film.mjs --still --gate`, advisory)
- Portrait: "nearly square" (a 372px-wide panel is the design), "tight stack" on one-line history rows, and a "touching" note on the hold-to-talk hint where the key chip sits inside the sentence with 6px margins (judged fine).
- Ring: window offset and satellite gutters are the scene layout; menu title inset note carried over from r2.
- Status: "translucent icon" on the thinking halo (the halo is the point).
- Settings: pane headings sit 4px off the content edge (kit window heading); Input and Window panes are short by design.
