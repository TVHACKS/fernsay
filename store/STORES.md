# Store listings and forms

What to paste into Play Console and Partner Center. `release.sh build` puts the packages into `dist/store`. Pictures are in this folder.

## Texts for both stores

**Name:** Fernsay

**Play title (30 at most):** Fernsay: private dictation

**Short description (80 at most):** Speak, and clean text appears in any app. It runs on your own device.

**Full description:**

Speak, and clean text appears in the app you are using.

Fernsay turns your voice into text on your own device. A second model then fixes the grammar, leaves out filler words and understands corrections: say "at three, actually four" and it writes "at four".

• Your voice never leaves the device and is never saved
• Works in any app with a text field
• Spells names the way they are written in the text in front of your cursor
• Writes lists when you say a list
• "Scratch that" deletes the last sentence
• A dictionary for names and words that you use
• The speech model knows 25 European languages. The cleanup was mostly tested in English.
• No account, no ads, no analytics

Fernsay works without internet after you have downloaded its models (about 2 GB). If you have a PC with a bigger model, such as Ollama or LM Studio, you can connect Fernsay to it. That is optional.

Fernsay is free software under the GNU General Public License 3. The source code is at https://github.com/TVHACKS/fernsay

**Added for Google Play, at the end:**

Fernsay uses Android's accessibility service to show its button over other apps while the keyboard is open, to type the text you dictate into the field you chose, and to read the name of the app and up to 300 characters in front of the cursor, so names are spelled right. It does not work in password fields and does not read the rest of your screen. You are asked before any of this starts.

**Added for the Microsoft Store, at the start** (its rules 10.2.4 and 11.16 ask for it):

When you start Fernsay for the first time, it downloads a speech model and a cleanup model (about 2 GB). The cleanup model is a generative AI model that corrects the text you speak.

**Added for the Microsoft Store, at the end:**

Hold Caps Lock to talk, or double-tap it for hands-free. You can choose another key. Shift + Caps Lock is the normal Caps Lock.

**Search terms (Microsoft Store):** dictation, voice typing, speech to text, transcription, offline, private, voice keyboard

**Category:** Productivity. **Price:** free. **Privacy policy:** https://tvhacks.github.io/fernsay/PRIVACY.html **Support:** https://github.com/TVHACKS/fernsay/issues

## Pictures

Google Play: `icon-512.png`, `feature.png` and the six pictures below (1080 x 1920, sample texts). Microsoft Store: `windows-icon-300.png` as the 1:1 app tile icon and the five `windows-` pictures (sample texts).

| File | Description for screen readers (140 at most) |
|---|---|
| `play-1-button.png` | A chat with the keyboard open. The round Fernsay button floats above it. |
| `play-2-listening.png` | Fernsay is listening in the chat, with buttons to cancel and to finish. |
| `play-3-text.png` | A finished message in the text field of the chat. |
| `play-4-home.png` | Home lists earlier dictations. A shopping list is open. |
| `play-5-dictionary.png` | The dictionary with names that Fernsay should spell the user's way. |
| `play-6-settings.png` | Settings for the look and color of the button. |
| `windows-1-listening.png` | A note is open. The Fernsay pill at the bottom shows that it is listening. |
| `windows-2-text.png` | The same note with a spoken list written as three numbered lines. |
| `windows-3-home.png` | Home lists earlier dictations with the app each one went to. |
| `windows-4-dictionary.png` | The dictionary with names that Fernsay should spell the user's way. |
| `windows-5-settings.png` | Settings for the talk key, the microphone and the look of the pill. |

## Google Play

### App content

| Form | Answer |
|---|---|
| Ads | No |
| App access | Everything works without an account |
| Target age | 18 and over. The app is not made for children |
| News, health, finance, government | No |
| Advertising ID | No |
| Content rating (IARC) | All other app types, every question No. Result: Everyone, PEGI 3, 3+ |
| AI-generated content | Fernsay corrects what the user said. It is a productivity app that uses AI for an existing function, which Google leaves out of that policy |

### Data safety

Google counts data as collected when it leaves the device, even when it goes to a server that the user set up. What stays on the device is not declared.

| Question | Answer |
|---|---|
| Does the app collect or share data? | Yes |
| Is all data encrypted in transit? | No. Inside the user's home network, Fernsay also talks to servers without HTTPS |
| Can users ask for deletion? | Optional question, left open. There is nothing to delete with us. Everything is on the device or on the user's own server |
| Data types | App activity: other user-generated content (the dictation and the text near the cursor) and installed apps (the name of the app the user is in). The same answers for both |
| Collected or shared | Collected. Not shared, because the user enters the server's address and starts each dictation |
| Processed only in memory | No, because Fernsay cannot know what the user's server does |
| Required or optional | Optional |
| Purpose | App functionality |

Voice recordings are not declared, because they stay on the device.

### Accessibility service

Not marked as an accessibility tool (`isAccessibilityTool` is absent), so the declaration form is needed.

- **Purpose:** app functionality.
- **What it does:** Fernsay is a dictation app. The service notices that a text field with a keyboard is open and shows a floating button there. When the user taps the button and speaks, the service types the finished text into that field. It reads the name of the app and up to 300 characters in front of the cursor, so names are spelled as they are already written there and the text fits in. For up to a minute after a dictation it reads that field again, to offer words that the user corrected for the dictionary. It does nothing by itself: each dictation starts with a tap.
- **Why no other API works:** only an accessibility service can put text into the fields of other apps without replacing the user's keyboard.
- **Data:** the text goes to a model on the phone, or to a server if the user entered one. Nothing goes to the developer.

**Video:** https://tvhacks.github.io/fernsay/store/accessibility.mp4 (`accessibility.mp4`, 0.7.4, with captions). The opening is from the Android emulator, the rest is one take on a Galaxy S24 Ultra with the names of other installed apps covered. Google asks for: the app being opened, the full disclosure, what happens after "Not now" and after "Agree", and the feature in use. Steps for a new one:

1. Open Fernsay from the launcher. Home shows "Floating button".
2. Tap it. The full text of "What the floating button does" is readable for a few seconds.
3. Tap "Not now". Open a chat and show that no button appears.
4. Go back, tap it again, tap "Agree", and turn on Fernsay in Android's settings.
5. Open a chat, tap the button, say a sentence with a correction, tap again. The text appears.

### Signing

Google signs with the key of the GitHub downloads (`~/.config/fernsay/app.jks`), uploaded on December 24, 2026. A phone can change between the two sources without deleting the app. Google allows another key only until open testing or production. Automatic protection (the installer check) is off, because it would block copies from GitHub.

### Testing

A personal account made after November 13, 2023 needs a closed test with 12 people who stay in it for 14 days in a row, before the app can go public.

The closed test "Alpha" is open in all countries. Testers join the Google Group `fernsay-testers`, then https://play.google.com/apps/testing/app.fernsay.

## Microsoft Store

- Reserve the name. Copy Name, Publisher and Publisher display name from Product identity into the top of `windows/msix.py`, then build again.
- Upload both `.msix` files, arm64 and x64, in one submission. The Store signs them.
- **Why `runFullTrust`:** Fernsay is a desktop program (Win32). It needs full trust for a talk key that works in every program, to type the finished text into the active program, and to run its speech and language models in processes of its own.
- **Microphone:** records only between the start and the end of a dictation. The recording is not saved.
- **Age rating questionnaire:** a utility, no violence, no user communication, no purchases, no location. It uses the internet for the model download and, if the user enters one, a server.
- **Notes for the tester:** open Fernsay, press Allow for the microphone and Download for both models on Home, and wait until they are done (about 2 GB). Open Notepad, hold Caps Lock, say a sentence and let go. The text appears in Notepad.
- **Live generative AI:** say yes in the submission. Users report bad output with "Report a problem" under Settings.
