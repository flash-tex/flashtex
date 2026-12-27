# FlashTeXPad — the iPad capture companion

FlashTeXPad is a small iPad app that turns a Pencil sketch or a photo into
LaTeX/TikZ **on your Mac**. You draw or photograph something on the iPad, add
a one-line instruction ("this is a matrix", "convert this to TikZ"), and send
it to the Mac app. The Mac converts it into a proposal that *you review and
approve on the Mac* before anything is inserted into your document.

The iPad never edits your Mac's `.tex` file directly. It shows the status of
each capture and, once a proposal exists, the returned LaTeX read-only.

It is also a LaTeX editor in its own right (**Editor** in the sidebar): open a
`.tex` file from Files or the bundled sample and write with the same rules the
Mac editor uses — see [The editor](#the-editor).

Source and full engineering notes: `apps/ios/README.md`.

## What you need

| | Requirement |
|---|---|
| Mac | FlashTeX for Mac ([install](README.md#quick-start-5-minutes)), on the same Wi-Fi network as the iPad |
| iPad | An iPad whose iOS version is supported by the Xcode you build with (the project is generated for iOS 17+; Xcode 26 was used for the recorded builds). iPad only — the target does not build for iPhone. |
| Build tools | Xcode with an iOS platform installed, a free or paid Apple ID (a *Personal Team* works), Python 3 for the project generator |
| Conversion | On the Mac: the capture bridge attached (*File › Captures › Turn On Conversion*) and an xAI (Grok) API key in Preferences — see [Capture conversion](gui.md#capture-conversion-the-only-model-backed-feature) |

There is no App Store or TestFlight build. You install it from source with
Xcode, exactly like any personal-team iOS project.

## Build and install on a device

1. Clone the repository and generate the Xcode project (only needed once, or
   after source files are added/removed):

   ```sh
   git clone https://github.com/flash-tex/flashtex.git
   cd flashtex/apps/ios
   python3 scripts/generate-xcodeproj.py
   open FlashTeXPad.xcodeproj
   ```

2. In Xcode select the **FlashTeXPad** target › *Signing & Capabilities*:
   tick *Automatically manage signing* and pick your team. The bundle
   identifier is `tech.jay3332.flashtex.FlashTeXPad`; if it is already taken in
   your team, change `BUNDLE_PREFIX` in `scripts/generate-xcodeproj.py` and
   regenerate. No extra capabilities are needed: local network, Bonjour
   (`_flashtex._tcp`), camera (QR scanning) and Keychain usage are already
   declared in `Info.plist`.

3. On the iPad enable **Settings › Privacy & Security › Developer Mode**
   (iOS 16+), restart when asked, then connect the iPad by cable (or pair it
   wirelessly in Xcode's Devices window).

4. Pick the iPad as the run destination and press **Run** (⌘R). The command-line
   equivalent is:

   ```sh
   xcodebuild -project FlashTeXPad.xcodeproj -scheme FlashTeXPad \
     -destination 'generic/platform=iOS' -allowProvisioningUpdates \
     DEVELOPMENT_TEAM=<TEAMID> CODE_SIGN_STYLE=Automatic \
     CODE_SIGN_IDENTITY="Apple Development" build
   ```

   followed by `xcrun devicectl device install app --device <udid> <path to FlashTeXPad.app>`.

5. First launch with a Personal Team: iOS refuses to open the app until you
   trust the developer certificate under **Settings › General › VPN & Device
   Management**. Free Apple IDs get a 7-day provisioning profile; rebuild from
   Xcode when it expires.

6. Allow the **Local Network** prompt the first time the app looks for your Mac.

If Xcode reports that the iPad's iOS version is not supported, update Xcode
(or its iOS platform download) — the installed Xcode must support the device's
iOS version.

To try the app without a device, run it in the iPad simulator
(`xcodebuild … -destination 'platform=iOS Simulator,name=iPad Air 11-inch (M3)'`);
the simulator has no camera and no Pencil, but the drawing canvas, photo
picker and the bundled sample image all work.

## Pairing with the Mac

Pairing is a one-time step per Mac. It uses a 6-digit code shown on the Mac
(valid for 120 seconds) to derive a shared key; the key is stored in the
iPad's Keychain and in `~/Library/Application Support/FlashTeX/pairs.json` on
the Mac.

On the Mac:

1. Open the **Captures** inspector (View › Toggle Captures, ⌘⇧I, or the
   toolbar's Captures button). Opening it starts advertising; the status pill
   turns green.
2. Click **Pairing code…**. The Nearby Companion window (⌘⇧N) opens showing
   the 6-digit code, a QR code, an "expires in N s" countdown, and below them
   the Bonjour name, the listening **port** and the Mac id (fp). *Copy code*
   copies the six digits.

**Rolling codes.** Each code is valid for 120 seconds; that bound is part of
the threat model and is never extended. If a code expires while the window is
still showing it and no companion has connected (for instance, iPadOS's
"Allow Paste" prompt sat unanswered), the Mac replaces it in place: a fresh
code, QR and key appear under the same attempt, the new code is announced to
VoiceOver, and the countdown shows "code 2 of 6". A companion that pastes the
old code afterwards is refused; use the code on screen. This repeats at most
five times (six codes, 12 minutes), after which the attempt ends with the
usual "code expired" message and *Show New Code* starts over. A code that
expires while FlashTeX is not running is not replaced: after relaunch the
window reports it expired and offers a new code.

On the iPad, open **Mac link**:

- **Find nearby Macs** — the Macs advertising on this network are listed by
  name; type the code and tap the Mac to pair, or
- **Scan QR…** — point the camera at the Mac's QR code (real iPads with
  VisionKit support), or
- **Paste** a `flashtex-nearby://pair?…` payload (the text the QR encodes) and
  tap **Pair from payload**, or
- type the fields by hand (host, port, TXT salt, TXT fp, Mac name, code) and
  tap **Pair**. The salt and fp are in the Mac's Bonjour TXT record; the
  QR/payload route is the practical one.

The Mac is normally found by Bonjour. If discovery fails (different subnet,
guest Wi-Fi with client isolation), type the Mac's IP address and the port
shown in the Nearby window before pairing. After pairing the iPad reconnects
by itself: at launch it tries the address the Mac last had, then Bonjour by
the Mac's fingerprint, with the stored key and no new code (the Mac must be
advertising — it does so at launch once a companion is paired, and whenever
the Captures inspector is open). **Reconnect** on the Capture screen and in
Mac link does the same on demand; **Forget pairing** removes the key (do
the same on the Mac with *Forget* next to the device name).

A code is single-use: if the connection drops before the Mac answers, show a
new code and pair again.

## Sending a capture

1. On the Mac, put the caret where the result should go. That is the
   destination: when the iPad asks, the Mac pins the caret for it. (*File › Captures ›
   Pin Insertion Point*, ⌘⌥P, still works as an explicit override; the
   Captures inspector says "(caret)" or "(pinned)".) The iPad's Capture
   screen shows the destination path and revision.
2. On the iPad's **Capture** screen, draw with the Pencil (or a finger), tap
   **Camera** to photograph a page (on the simulator, **Photo…** picks from
   Photos instead), or **Sample image**. **Clear** empties the canvas.
3. Tap an instruction chip — *Convert to TikZ*, *Transcribe as LaTeX*, *This
   is a matrix*, or one you sent recently — or type your own (at most 4096
   bytes).
4. Tap **Send**. That is the only tap: the PNG is rendered, validated, saved
   on the iPad and sent. A problem (empty canvas, not connected, image too
   large) is shown in red and nothing is sent.
5. On the Mac the capture appears in the Captures inspector at once and
   converts on its own (with a conversion provider configured; otherwise the
   row offers **Convert**). When the proposal is ready, read it — syntax
   coloured — and click **Insert at caret**. **Edit** lets you change the
   text first, **Review…** opens the full sheet (shadow compile, ambiguities),
   **Reject** discards it. Nothing is inserted without that click; ⌘Z undoes.

### What the iPad shows

Each capture is a row in the captures list with a status:

| Status | Meaning |
|---|---|
| drafted — not sent | Saved on the iPad, not sent yet (only after an interrupted launch; Send drafts and sends in one step) |
| sending… / re-sending (attempt N, same capture_id) | In flight; a retry after a dropped connection reuses the same id, so the Mac never stores a duplicate |
| received | The Mac stored it (durable when a bridge is attached; otherwise "Mac inbox, no bridge attached — not converted yet") |
| refused by the Mac: `<code>` | e.g. `invalid_image`, `image_too_large`, `revision_mismatch` (the Mac document changed since the pin — re-pin and send again), `capture_id_conflict` |
| not acknowledged (…) — retry re-sends the same capture_id | The connection dropped before a receipt; **Retry** is safe |
| discarded before sending | A draft from an older version you discarded |

After a receipt the iPad polls the Mac every 2 seconds and shows the outcome:
*journaled* → *converting* → *proposal ready* (the LaTeX text appears, read-only)
→ *inserted (revision N)* — the row shows **Inserted on Mac ✓** — / *rejected* /
*conversion failed*. **Refresh status**
polls once more. Polling stops at a final state, after 5 minutes, or when the
Mac cannot answer ("outcome unavailable").

Captures, receipts and outcomes are saved on the iPad and restored after a
relaunch; an interrupted send comes back retryable with the same id.

## The editor

**Editor** in the sidebar opens a `.tex` buffer (*Open .tex…* from Files, or
the bundled `demo.tex`). It is the Mac editor's behaviour on the iPad — the
rules are literally the same code, shared between the two apps:

- **Colouring** — commands, environment names, braces, comments, inline and
  display math (`$…$`, `\[…\]`, `align` and friends), verbatim bodies,
  `\ref`/`\cite` keys and `\newcommand` definitions, in light and dark.
  Only the lines you edit are re-coloured, so long documents stay fluid.
- **Auto-close** — `{`, `[`, `(` and `$` insert their closer after the caret;
  `\(` and `\[` get `\)` / `\]`; `\left(` in math gets `\right)`. Typing
  the closer steps over the one that was inserted, Backspace between an
  inserted pair removes both, and nothing is paired in a comment, after a
  backslash, before a word, or on a `$` that closes math already open.
- **Return** — keeps the line's indentation; after `\begin{itemize}` (and any
  environment except `document` and verbatim ones) indents the body by four
  spaces, starts a list body with `\item ` (`\item[] ` in `description`,
  `\bibitem{} ` in `thebibliography`) and adds the matching `\end{…}` when
  it is missing; Return on an `\item` line with text continues the list,
  Return on a bare `\item` just breaks the line.
- **Matching** — the bracket or `$` pair around the caret is highlighted.
- **Completion** — type `\` and the list below the editor offers the commands
  the document already uses, then the compiler's whole vocabulary (the same
  inventory as the Mac, with its one-line documentation); `\begin{` offers
  environment skeletons, `\ref{` labels and `\cite{` keys from the document.
  Math-only symbols are hidden in prose and vice versa, and a beamer- or
  letter-only command is hidden once the document declares another class.
  Tapping a row (or Tab) inserts it; a snippet such as `\frac{}{}` puts the
  caret in the first group and Tab jumps to the next.
- **Diagnostics** — ⌘E (or the count button above the editor) shows the
  compile diagnostics list beside the text.

With a hardware keyboard (hold ⌘ for the list):

| Keys | Action |
|---|---|
| ⌘Z / ⇧⌘Z | Undo / redo |
| ⌃Space | Show completions |
| Esc | Hide completions, leave a snippet |
| Tab | Accept the first completion, else next snippet placeholder, else indent |
| ⌘/ | Toggle `%` comment on the selected lines |
| ⌘] / ⌘[ | Indent / outdent the selected lines |
| ⌘⇧B / ⌘I | Wrap the selection in `\textbf{}` / `\textit{}` (empty selection: caret inside) |
| ⌘E | Toggle the diagnostics panel |

With the on-screen keyboard a bar above it offers `\`, `{ }`, `[ ]`, `$`,
`^`, `_`, `\frac`, `\sqrt`, `\begin`, `\item`, Tab, undo and redo; the
characters behave exactly as typed ones (a tapped `{` closes itself). The bar
hides while a hardware keyboard is attached.

The buffer stays on the iPad: it is not sent to the Mac and not compiled
(transfer-v1 carries captures, not documents). Diagnostics come from a
`compile_result` file you open or the bundled fixture.

## Limits

- The iPad cannot approve, reject or edit a proposal; only the Mac can.
  The returned LaTeX is read-only on the iPad.
- No push from the Mac: the iPad polls.
- No camera capture inside the app — use the Photos picker (take the photo
  with the Camera app first).
- Conversion needs the Mac's bridge and an xAI API key; without one the Mac
  reports `provider_disabled` / `provider_auth_missing` and the capture stays
  journaled.
- The pairing code is short (about 20 bits) and the connection has no forward
  secrecy; pair on a network you trust. One code pairs one device.
- Wi-Fi only, same network; no cloud relay.
- Real-device runs were not part of the recorded test evidence (simulator
  only, `docs/evidence/ios-acceptance-2026-09-12/`); the pairing and send
  paths are the same code as the Mac-side reference client.
