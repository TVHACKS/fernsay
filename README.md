# Fernsay

Voice dictation for Android and Windows that works without a cloud. Speak, and clean text appears in the app you are using.

- Your voice never leaves the device. A speech model on the phone or PC turns it into text.
- A second model fixes grammar, leaves out filler words and understands "at three, actually four". It runs on the same device, or on a server you choose.
- It reads the app's name and the text in front of the cursor, so it spells names the way they are written there. You can turn that off.
- No account, no ads, no analytics. See the [privacy policy](PRIVACY.md).
- Free software under the [GNU GPL, version 3](LICENSE).

The look follows [Saylark for Mac](https://github.com/btahir/saylark) by Bilal Tahir (MIT). `THIRD_PARTY.md` lists everyone whose work is in Fernsay.

## Install

Get the newest files from [Releases](https://github.com/TVHACKS/fernsay/releases). The first start offers two downloads: the speech model (671 MB, needed) and the cleanup model (1.2 GB, not needed when you use a server). The speech model comes from Hugging Face and the cleanup model from this repository's releases. Both downloads go on after a lost connection and are checked before use.

**Windows 11, x64 or ARM64.** Unpack `fernsay-…-windows-x64.zip` (most PCs) or `fernsay-…-windows-arm64.zip` (Snapdragon) into a folder that stays, for example `%LOCALAPPDATA%\Fernsay`, and start `fernsay.exe`. The program is not signed, so Windows shows a warning: choose More info, then Run anyway. If Home asks for a Microsoft component, its button opens Microsoft's download.

**Android 13 or newer, 64-bit ARM.** Open `fernsay-….apk` and allow the installation. Home then lists what is missing: the models, the microphone, and the floating button, which is an accessibility service. If Android says that the setting is restricted, open Settings > Apps > Fernsay, tap the three dots, choose Allow restricted settings, and try again.

## Use

- Windows: hold Caps Lock to talk, or double-tap it for hands-free. Esc cancels. Shift + Caps Lock is the normal Caps Lock. You can choose another key.
- Android: tap the floating button to talk and again to finish, or hold it while you talk. It shows only while the keyboard is open, and never for password fields.
- "Scratch that" deletes the sentence before it, and "scratch all that" deletes everything before it.
- The dictionary takes only the right spelling of a word. Text that sounds like it is changed to it. When you correct a word that Fernsay wrote, it offers to add your spelling.
- The history keeps text for 7 days or as long as you choose, never sound.

## Use your own server

Without a server, the device cleans the text. A bigger model on a PC is faster and makes fewer mistakes. Under Settings > Cleaning up the text, enter the address, a key if the server wants one, press Test and choose a model.

| Program | Address | To do on the server |
|---|---|---|
| Ollama | `192.168.1.20:11434` | set `OLLAMA_HOST=0.0.0.0` |
| LM Studio | `192.168.1.20:1234` | turn on "Serve on Local Network" |
| llama.cpp | `192.168.1.20:8080` | `llama-server --host 0.0.0.0 --api-key …` |
| vLLM | `192.168.1.20:8000` | `vllm serve … --api-key …` |
| An online service | `https://…/v1` | the text you dictate goes to that company |

Use your PC's address instead of `192.168.1.20`. Any server with OpenAI's chat standard (`/v1/models` and `/v1/chat/completions`) should work. Fernsay sends to unencrypted addresses only inside your home network or VPN. Everything else needs `https://`.

If the server does not answer in time, the device does the cleanup, or you get the text as spoken. A model of 4 billion parameters or more that answers within a second works best. Fernsay asks thinking models not to think. Tested with llama.cpp and Fernsay's own server program; the others follow the same standard.

`server/gateway.py` is a small server program for people who run a llama.cpp router with several models. It uses the model that is already loaded and never swaps one out. Run it with `FERNSAY_LLM_URL`, `FERNSAY_LLM_KEY_FILE` and `FERNSAY_MODEL` set (see the top of the file and `server/fernsay.service`), and set Kind of server to "Fernsay's server program" under Advanced.

## How good and how fast

Two tests, 2026-12-24. The first is 151 public recordings of people dictating (the open part of [Voice Arena's dictation test](https://voicearena.com/dictation-bench)). A judge model looks for what the speaker would still have to fix. The second is 115 sentences of our own with fillers, corrections, lists, names and other languages.

| | Recordings with nothing to fix | Own sentences right |
|---|---|---|
| Speech model alone | 50 % | |
| With the model on the device (Muesli 2B) | 66 % | 98 |
| With the device model of Fernsay 0.6 | 54 % | 77 |
| With a server (Muse Glimmer 1.5 30B) | 60 %, measured with another speech model | 114 |

Voice Arena lists 83 % for Wispr Flow and 64 % for ChatGPT's dictation. Those numbers come from all 761 recordings and a stricter judge setup, so they show the distance only roughly. Most of what is left to fix in Fernsay are words that the speech model misheard, often names.

With the models on the device, a 12 s recording became text 1.1 s after the last word on a Snapdragon laptop and after 1.5 s on a Galaxy S24 Ultra. In longer dictations Fernsay cleans finished sentences while you still talk. On the phone, the text of a 45 s recording appeared after 1.7 s instead of 4.8 s.

## Known limits

- The speech model knows 25 European languages. The cleanup on the device was made for English. In our ten sentences in other languages it got 7 right.
- The dictionary offer is not checked in browsers.
- One phone, one ARM64 laptop and the Android emulator were used for testing. The x64 build ran on that laptop through Windows' emulation, not yet on an Intel or AMD PC.

`DEVELOPING.md` says how it is built.
