# Developing Fernsay

## How it works

1. The app records and turns speech into text with sherpa-onnx and Parakeet TDT 0.6b v3. It cuts long recordings into pieces of 8 to 25 s where it is quiet, because the model loses words in longer ones. The model takes no language and guesses anew for each piece, so `letters.rs` and `Letters.java` make a copy of its last part that scores Cyrillic and Greek lower unless the device or the keyboard in use is set to such a language. When a piece still comes out in such letters, somebody spoke that language. When it has very few words for its length, somebody may have, because the model then skips words. The app cuts the piece at its longest pause, hears both halves again, and so on, then leaves out the words in those letters. If no such letters turn up, the first result stands. With "Several languages in one dictation" on, all letters are allowed, though Latin ones are still preferred, and the app hears each phrase between two pauses on its own. Phrases next to each other in the same letters are then heard once more together, unless words get lost that way.
2. `cleanup.rs` or `Tidy.java` sends the text to the server from Settings.
3. If the server does not answer, llama.cpp on the device cleans the text with Muesli cleanup v15 2B. A cleanup model with "muesli" in its file name gets the prompt it was trained on, every other model gets Fernsay's. In a long dictation it cleans finished sentences while you still talk.
4. The app compares the result with what was said. If too many words are not the speaker's own, it keeps the text as spoken.
5. The text goes into the focused field, or to the clipboard if that fails.

`shared/` holds what both apps use: `window.html` (the screens), `settings.json` (every setting with its limits and default), `models.json` (the downloads with their checksums), `words.txt` (ordinary words the dictionary leaves alone), `npu.c` (see below) and the test cases. `server/prompt.json` has the instructions for the cleanup model. The matching by sound is in `windows/src/sounds.rs` and `Sounds.java`, with the same rules.

Both apps draw their settings page from `shared/settings.json`. A new entry there shows up on the page, and the apps replace a missing or impossible value with its default.

## Building

Everything is built on Linux. `setup-windows-toolchain.sh` installs the compilers for Windows. `windows/build.sh` tests and builds both chips into `dist/`. `android/build.sh` needs the Android SDK and JDK 21, checks the code on the JVM and writes `dist/fernsay.apk`, signed with the key in `~/.config/fernsay`, which it makes on the first run. `cd server && python3 -m unittest test_gateway` tests the server program.

`python3 bench/cleanup_bench.py basic corrections held` scores the model that is loaded behind the server program. The sentences in `held` were not used to write the instructions.

## NPU

llama.cpp asks each of its parts for `ggml_backend_init`, and the builds of its part for Qualcomm's NPU lack that function. `shared/npu.c` is a small library that has it and passes the question on. The build scripts put it in the part's place and give the part another name. If the model does not start on the NPU, the app uses the processor.

The phone uses the NPU by default. The laptop uses the processor, which is faster there; the NPU keeps the processor cores free.

Cleanup time per text, measured 2026-12-23 with Qwen4 on the server (Snapdragon laptop: 29 words; Galaxy S24 Ultra: 17 words):

| | Server | Own model, processor | Own model, NPU |
|---|---|---|---|
| Laptop | 0.21 s | 0.78 s | 0.94 s |
| Phone | 0.12 to 0.18 s | about 1.0 s (other sentences) | 0.69 s |

The times above and below for the device's own model are from Fernsay 0.6 and its cleanup model. On the laptop, with a 12.5 s recording and the processor, the cleanup took 0.74 s with the model of 0.7 and 0.84 s with the old one. Speech took 0.33 s. On the phone, with the NPU, speech took 0.4 s and the cleanup 1.1 s. With a 45 s recording the text came 1.7 s after the last word when working ahead, and 4.8 s after it otherwise.

Working ahead, time from the end of speech to the text, with the device's own model and a recording of about 40 s: on the laptop 0.66 s instead of 4.2 s, on the phone 0.94 s instead of 5.95 s (speech and cleanup together, one recording per device). It only runs when the device does the cleanup. With the server, the same recording took about 2.1 s on the laptop (Muse loaded), because the speech part then starts after the last word.

## Gateway

`POST /v1/clean` with `Authorization: Bearer <token>` and `{"text": "...", "terms": ["..."]}` (and, if you like, `system` for other instructions and `keep` for how much of the text has to stay, 40 to 95) returns `{"text": "...", "cleaned": true, "ms": 80}`. It uses one of the model server's two slots and logs no dictated text.

## Trying things out

Windows: `cargo build --features fake` makes a test build that hears `voice.wav` instead of the microphone and keeps its files beside the program. `fernsay.exe recording.wav | more` tests the server and times speech and cleanup with the installed settings. `--quiet` starts the app without its window.

Android: `TIMING=1 android/build.sh` adds a timing test. `adb shell am instrument -w -e wav NAME.wav app.fernsay/.Timing` runs it with a 16 kHz mono recording from `Android/data/app.fernsay/files`. `-e local 1` leaves the server out. `-e talk 1` plays the recording at its real speed and compares working ahead with cleaning at the end. Android stops the app afterwards, and the button stays away until you turn Fernsay off and on under Accessibility. A `setup.json` in the same folder, with any of the settings, is taken in once and removed.

## Releases

Raise the version in `windows/Cargo.toml` and `android/AndroidManifest.xml` (both apps have the same one), commit, then run `release.sh build` where the compilers are and `release.sh publish NOTES.md` where `gh` is logged in.
