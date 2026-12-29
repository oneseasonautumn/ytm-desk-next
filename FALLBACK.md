# Public YouTube audio fallback

Based on oneseasonautumn/ytm-desk-next at 646fc5f. Enabled automatically when the original playback download fails with a Premium-only message or an ordinary playback error. The original queue ID, title, artist, artwork and lyric lookup stay in place. The public recording may differ in timing.

The app uses its existing yt-dlp runtime and proxy settings. It searches for the song and artist with and without “lyrics”. Candidates must match the song and artist. Exact normalized titles score 300. Close titles score 153–165 with one edit per eight characters and a maximum of two. Lyric videos earn 300 extra points and matching artist channels earn 30. Custom channel bonuses apply after filtering. Ties preserve search order. The app checks up to four candidates and requires explicit public availability on inspection. Unknown, unlisted, live and marked cover recordings are rejected. A misleading upload can still pass, and unusual credits or extra title text may prevent a match.

Successful choices use youtube-fallback-bindings-v3.json (with an extra suffix for custom channel settings) in the app's local data folder. Older choices are ignored. To reset the choices, close the app and rename that file. Original cached files take priority.

## Windows build

Use the source ZIP directly or apply the patch to a clean checkout of the fork at 646fc5f with git apply. Do not apply the patch to the updated ZIP.

Install the Tauri 2 Windows prerequisites, Rust stable with MSVC, Node.js 22.12+ and 7-Zip. In PowerShell from the project root run

    npm ci
    npm run build:windows

The fork also includes a Windows installer workflow under GitHub Actions → Build. For the standalone matching tests run

    rustc --edition 2024 --test src-tauri/src/youtube_match.rs -o match-tests.exe
    .\match-tests.exe

## Playback checks

Use a recording you have permission to play. Check ordinary playback first, then a Premium-only entry with a matching public lyric upload. Confirm the original artwork and title remain visible through seek, next and previous. Check that a cover-only search fails without playing the cover. The runtime must be available for online search. No audio is bundled.

## CJK search and window update

For a fresh installation use this source tree. The separate incremental patch applies only to the preceding ytm-public-fallback-source.zip.

The app checks the song title and artist together for kana, Hangul and Han characters. It searches the original spelling with 歌詞, 歌词 or 가사, the romanized spelling with lyrics, and the original terms with and without lyrics. For 夜紛い by ヨルシカ it knows Yomagai and Yorushika locally. Other CJK names may send the title and artist individually to the existing Google romanization service during online fallback. Each request has a three-second timeout. A failed lookup leaves the original spelling available. Han-only names default to Mandarin when there are no Japanese or Korean script cues. Readings, stage names and alternate spellings can differ.

The app uses the same aliases during search and final verification. Errors distinguish missing public status, changed video IDs, metadata request failures and version mismatches. This update retains the public-only check. It does not guarantee that a particular video is playable.

For a layout check, set the sidebar wide, then resize to 710 by 510. The sidebar should shrink, long titles should truncate and error text should wrap while the close button remains accessible.
