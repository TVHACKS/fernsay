# Fernsay privacy policy

Last changed: December 24, 2026

Fernsay is a dictation app for Android and Windows. It has no accounts, no advertising, no analytics and no servers of its own. The people who make Fernsay receive nothing that you say, write or set in it.

## What the app uses

**Your voice.** Fernsay records only from when you start a dictation until you finish it. Your device turns the recording into text itself. The recording stays in memory, is never saved and never leaves the device.

**The text of your dictation.** Fernsay fixes grammar and leaves out filler words in one of these places:

- On your device, with a model that runs there.
- On a server, only if you enter its address in Settings. That can be a PC of yours or an online service that you choose. The text, the words in your dictionary, your key and, if "Use the text nearby" is on, the app's name, its kind and the text near the cursor go to that address. If it belongs to a company, that company's privacy policy covers what happens there. Outside your home network or VPN, Fernsay sends only over an encrypted connection.

**Text near the cursor.** When you dictate, Fernsay reads the name of the app you are in and up to 300 characters in front of the cursor. In a browser on Windows it also looks at the window's title to tell which site is open. It uses this to spell names the way they are already written there, to add a missing space, and to match the style of an email or a chat. The app's name, its kind and those characters go to the cleanup model together with your dictation: to the model on your device, or to your server if you entered one. Fernsay does not save those characters. The history keeps the app's name (see History). The switch "Use the text nearby" in Settings turns this off. The Android app then still reads the one character before the cursor, for the space, and that stays on your device.

**Words you correct.** If "Suggest words for the dictionary" is on, Fernsay looks at the text field you dictated into for up to a minute after a dictation, to notice a word that you corrected. This stays on your device and is not saved, except a word that you add to the dictionary yourself.

**Clipboard.** If Fernsay cannot type the text into a field, it copies it or offers to. On Windows it also pastes text of several lines through the clipboard and puts back what was there before.

**History.** The text of your dictations stays on your device for as many days as you choose, 7 at first, with the name of the app you dictated into. You can delete one entry, delete all, or keep nothing.

**Settings and dictionary.** They stay in the app's folder on your device. A key or password for your server is stored there too, without extra encryption.

## Accessibility service on Android

Fernsay uses Android's accessibility service to show its floating button over other apps while the keyboard is open, to type the finished text into the field you chose, and to read the app's name and the text near the cursor as described above. It does not read the rest of the screen, does not work in password fields, and does nothing before you have agreed to this in the app.

On Windows, Fernsay asks Windows which text field is active and what it holds, for the same purposes. It listens for its talk key and does not record other keys.

## Downloads

When you press Download, your device gets the speech model from Hugging Face (huggingface.co) and the cleanup model from GitHub (github.com). Both see your internet address, like any website does, and each has its own privacy policy.

## Deleting your data

Delete the history in Settings. Removing the app on Android deletes everything it stored. On Windows, delete the folder you unpacked Fernsay into and the folder `%LOCALAPPDATA%\Fernsay`.

## Children

Fernsay is not made for children under 13 and collects no data from anyone.

## Changes and contact

Changes to this policy appear on this page with a new date. Questions: https://github.com/TVHACKS/fernsay/issues
