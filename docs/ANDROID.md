# The app for Android

A shell round the page the PC serves to phones and tablets
([A phone or tablet as a panel](CONFIGURATION.md#a-phone-or-tablet-as-a-panel)). The page draws the
panel, in the app as in a browser; nothing is drawn twice. The app adds what a browser cannot do at
an address in a home network:

- the screen stays on and is whole, and its own light follows the panel's brightness;
- Android's screensaver: the panel by itself while the device charges;
- the device's home screen, if you want: an old phone that starts as a panel;
- the quickest way to show a video of the PC's screen, which browsers keep for pages they trust;
- it finds the PC again when that has another address;
- a demonstration without a PC.

What it keeps and sends is on the [privacy page](https://syntensa.github.io/libre-panel/android-privacy.html).

- [Installing it](#installing-it)
- [Using it](#using-it)
- [How it is made](#how-it-is-made)
- [Building and trying it](#building-and-trying-it)
- [For the maintainer: the key](#for-the-maintainer-the-key)
- [For the maintainer: Google Play](#for-the-maintainer-google-play)
- [Each year](#each-year)

## Installing it

It runs on Android 6 and newer. Open the
[latest release](https://github.com/syntensa/libre-panel/releases/latest) on the device and tap
`libre-panel-<version>.apk`. Android asks once whether your browser may install apps, and Google's
Play Protect may want to look at an app it does not know yet. It is not in Google Play.

A newer version goes over the old one the same way, and the device stays connected. It is seldom
needed: the panel itself comes from the PC and is always as new as Libre Panel there.

In some countries Android has asked since September 2026 that Google knows who made an app
([where](https://developer.android.com/developer-verification)). Where it does not let this one in
for that, use the device's browser: that needs no app at all.

## Using it

On the PC open *Settings → Panel → Phone or tablet as a panel → Show
the code*. In the app type the address and the code and tap *Connect*; or scan the QR code with the
camera and tap *Open in the app* on the page that opens. *Demonstration without a PC* shows a panel
with made-up readings. A question that got lost, as a wireless network that wakes up does with the
first one, is asked once more by itself.

*Back* on the panel opens the menu: another PC, the screensaver, the home screen, about the app.

- **Screensaver.** The menu leads to Android's page for it: choose *Libre Panel*, and *While
  charging* for when. A touch ends it. In a dark room Android 17 may show a clock of its own instead.
- **Home screen.** The menu leads to Android's page for it. From then on the device shows the panel
  as soon as it has started; take its screen lock off, or it waits there. *No longer the home screen*
  in the same menu takes it back, and *Settings of this device* is there meanwhile.
- **Brightness.** At 100 the device is as bright as its own settings say, below that so much of it.
- **While the PC is off** the panel says so and tries again by itself. After ten minutes the screen
  is as dark as it gets, but stays on.
- **Where it says that Android System WebView is too old:** update *Android System WebView*
  (Android 7 to 9: *Chrome*) in the Play Store. The page needs version 96 or newer.
- **The PC does not answer:** as in a browser
  ([what may be in the way](CONFIGURATION.md#a-phone-or-tablet-as-a-panel)). A device with mobile data
  on may look for the PC out there: switch that off.

## How it is made

`android/` has no library and no plugin for the build: a dozen Java classes, a manifest, some
resources.

| Where | What |
|---|---|
| `java/librepanel/core` | what needs no Android, and is tested without: `Address` (which addresses are a home network's), `Pc` (let in with a code; is this the right PC), `Relay`, `Finder`, `Course` (when to try again), `Light` |
| `java/librepanel/app` | `PanelActivity` (the window, the menu), `PanelView` (the page, with the relay), `PanelDream` (the screensaver), `Screen`, `Keep` (what it remembers) |
| `java/librepanel/app/SinceNN` | what came with a newer Android: only these classes may use it, `build.py` checks that |
| `assets/demo` | the demonstration's page; `build.py` puts the website's live panel beside it |
| `res` | the words (ten languages), the layout, the icon |
| `AndroidManifest.xml` | the app's name (once published it can never change, so it stands here alone), its permissions |

**The relay.** The page is not opened at the PC's address but at `http://127.0.0.1:<port>/<word>/pc/`,
a small server in the app that passes each request on to the PC and each answer back, byte by byte
and at once. Three things come of that. A browser trusts a page of the device itself, as it does
https, and gives it WebCodecs. The page stays the same page when the PC's address changes. And the
WebView speaks to the app and to nobody else: its own network is 127.0.0.1 alone (`res/xml/network.xml`),
every other address is answered with 403 before it is asked, and each answer carries a policy that
says so to the page as well.

The computer's own pictures (`GET /video`) pass through it like everything else, each on its way as
soon as it is there. The page says of nearly every one that it was shown (`POST /video`), and by that
the PC knows when to send the next: these words go over one connection that stays, not each over a new
one, which would take the way to the PC and back once more.

Two other ways were weighed. The PC's address straight in the WebView gives no WebCodecs, needs
unencrypted http allowed for every address, and loses the page's memory with each new address. An
https origin of the app's own whose requests it answers itself (`shouldInterceptRequest`) gives
WebCodecs too, but the WebView reads such an answer in pieces it fills first (its source: 2 KB in
version 113 and later, the whole buffer in 95): the line of messages, which has no end, would hang in it; and it does
not show the app what a request sends.

Any app on a device can reach 127.0.0.1. So the relay answers only where the address begins with a
word of 128 random bits, and only the page's own Host and Origin.

**Which PC.** What a phone shows to be let in (its token) goes to the PC that let it in and to no
other. Before the app opens the page it asks `GET /here` with a number drawn for that one question;
the answer is the SHA-256 of what the PC keeps of the token and that number. Where the PC does not
answer for 20 seconds, the app asks the other addresses of its network the same (at most 254, once,
then after 2, 10 and every 30 minutes).

**Every request the app can make:**

| To | What | When |
|---|---|---|
| the address typed | `POST /pair` with the code and the device's model | *Connect* |
| the PC, and the neighbours when it is lost | `GET /here?phone=&ask=` | before the page opens; while the PC is lost |
| the PC | what the page asks: `/`, `/phone/...`, `/live`, `/file/...`, `/video`, `POST /video`, `POST /screen`, `POST /told` | while the panel is seen |
| the network's name server | the PC's name, where one was typed instead of a number | *Connect*; while the PC is lost |

*Website*, *Privacy* and *Update* open the browser or the store. All of this goes only to addresses
of a home network: 10/8, 172.16/12, 192.168/16, 169.254/16, 100.64/10, 127/8, and for IPv6 ::1,
fe80::/10 and fc00::/7. Each address is checked as it is connected to, after a name was looked up.

**Permissions.** `INTERNET`. An app made for Android 17 also needs `ACCESS_LOCAL_NETWORK`, which the
person is asked for; an app made for Android 16, as Google Play wants it now, has the home network with
`INTERNET` and is [not to name the other](https://developer.android.com/privacy-and-security/local-network-permission).
The code for the question is there, and `build.py apk --target 37` makes such an app to try.

**From Android 6 on** (`minSdkVersion` 23): the program that draws is WebAssembly with reference types,
which Chromium has since version 96. Android 5's last WebView is 95, Android 6's is 106. `targetSdkVersion`
is 36, what [Google Play asks for](https://developer.android.com/google/play/requirements/target-sdk)
since 31 August 2026.

**An activity from the background** is not allowed since Android 10, so the app cannot open itself when
the charger goes in. The screensaver is Android's own way for that.

## Building and trying it

Java 17 or newer, Python, and the Android SDK with `platforms;android-36` and `build-tools;36.0.0`
(`ANDROID_HOME`):

```bash
python android/build.py test       # the plain classes (JUnit, downloaded once and checked)
python android/build.py apk        # android/build/libre-panel-<version>-debug.apk
pytest tests/test_android_app.py   # the page through the relay in Chromium, the words, the manifest
export LIBRE_PANEL_ANDROID_APK=android/build/libre-panel-<version>-debug.apk
pytest tests/test_android_device.py   # on an emulator or a phone to try things on
```

`build.py` calls Android's own tools one after the other (aapt2, javac, d8, apksigner; bundletool for
the store). Gradle's plugin would do the same, with some two hundred jars to check and a new version of
it and of Gradle to follow each year. Two builds of one commit are the same, byte by byte, up to the
signature.

The computer's own pictures are tried with a recorded stream of the engine's
(`tests/data/phone_stream.lpv`), so that an emulator needs no engine beside it. `python
tests/phone_stream.py <libre-panel-engine>` records it anew, which it needs only where the stream's
format changes (the head of `rust/app/src/phone_video.rs`).

The workflow *Android* (`.github/workflows/android.yml`) does all this when the app, the page or the
phones' server changed, and for a release: Android 9 (whose WebView is too old, which the app has to
say), 13, 16 and, as a trial, 17. What it saw is in the run's files `android-said-...`.

## For the maintainer: the key

Android takes a newer version of an app only where it is signed with the same key. Whoever has the key
can publish as Libre Panel; if it is lost, everybody has to uninstall the app and install it anew. So
nobody but you makes it, on your own computer, and it is never in the repository.

**1. A Java, for the program that makes keys.** Install *Temurin 21 (LTS)* from
[adoptium.net](https://adoptium.net), with the choices as they are. Open a new terminal (Windows:
*Terminal* or *PowerShell*) and type `keytool -help`: it lists commands beginning with `-certreq`.

**2. The key.** Make a folder of your own that no cloud copies and go into it (a terminal on Windows may
begin in `C:\WINDOWS\system32`, where no file can be written):

```
mkdir $HOME/libre-panel-key
cd $HOME/libre-panel-key
```

Then type this in one line:

```
keytool -genkeypair -keystore libre-panel.keystore -storetype PKCS12 -alias libre-panel -keyalg RSA -keysize 4096 -validity 36500 -dname "CN=Libre Panel"
```

It asks for a password (nothing shows while you type; let a password manager make one of 20 letters and
digits), then for it again, and says *Generating 4,096 bit RSA key pair*. `Libre Panel` goes into the
certificate as its owner, which everybody can read. The folder now has `libre-panel.keystore`, about 4 KB.

**3. What it is known by.**

```
keytool -list -v -keystore libre-panel.keystore -alias libre-panel
```

Copy the line that begins with `SHA256:` into the password manager. Every APK can be held against it.

**4. Safe, twice.** The file `libre-panel.keystore` and its password, in two places that do not burn or
break together: say, attached to the entry in your password manager, and on a USB stick in a drawer
elsewhere, the password on paper beside it. Take the file from one of them once and repeat step 3 with
it: it says the same `SHA256:`.

**5. Into GitHub's secrets.** They can be written there and used by workflows, never read again. The
file goes in as text. Windows (PowerShell), which puts it on the clipboard:

```
[Convert]::ToBase64String([IO.File]::ReadAllBytes("$PWD\libre-panel.keystore")) | Set-Clipboard
```

Linux: `base64 -w0 libre-panel.keystore`, and copy what it prints. On GitHub, in the repository:
*Settings → Secrets and variables → Actions → New repository secret*, twice:

| Name | Secret |
|---|---|
| `ANDROID_KEYSTORE_BASE64` | the text from the clipboard |
| `ANDROID_KEYSTORE_PASSWORD` | the password |

The page then lists both names, without their values.

**6. The first signed app.** *Actions → Android → Run workflow*, tick *Also make the signed APK and the
bundle*, *Run workflow*. When all is green, the run's page has `android-signed` under *Artifacts*: a zip
with `libre-panel-<version>.apk` and `libre-panel-<version>.aab`. In the log of the job *signed* the
line *certificate SHA-256 digest* is your `SHA256:` in small letters without colons. Install the APK on
a phone (Android asks once whether your browser may install apps) and connect it with your PC.

From then on each release has the APK among its files. Without the secrets, or where a try in an
emulator failed, a release has none, and the log of its job *android* says why.

**7. The link in the page.** Phones with Android are offered *Open in the app*: `APP_ID` in
`data/phone/phone.js` is the app's name from the manifest. Whoever has no app is led to the website's
part about it (`APP_PAGE`), where it is downloaded. When the app is in Google Play, take
`S.browser_fallback_url` out of that link: then the browser leads to the store by itself.

If the key is lost or in wrong hands, see *Upgrade your app signing key* under
[Use Play App Signing](https://support.google.com/googleplay/android-developer/answer/9842756).

## For the maintainer: Google Play

Only the account's owner can do these steps. What Google asks changes; this is as of December 2026, and
the names of pages are the English ones.

**1. The account.** [play.google.com/console/signup](https://play.google.com/console/signup), with a
Google account that has two-step verification. You are 18 or older; it costs 25 US dollars, once, by
card (no prepaid ones). *Personal* is the type for one person. Google then asks for your legal name, your
address and an identity document, and that you open its app *Play Console* on an Android phone of yours.
This may take days. The name you choose as *developer name* is public; so is the e-mail address for
users: take one made for this.

**2. Trader or not.** Every account must say whether it is a trader in the sense of European law
(*Manage account → Account details → About you*). A free app without advertising, as a hobby, is
[unlikely to be one](https://support.google.com/googleplay/android-developer/answer/17594752); Google says
that it cannot decide that for you, and neither can this page. A trader's address and phone number are
shown to everybody.

**3. The app.** *Create app*: name `Libre Panel`, language English (United States), *App*, *Free*.
Before the package name `io.github.syntensa.librepanel` is used for the first upload, be sure of it: it
stands in `android/AndroidManifest.xml` and can never change afterwards.

**4. The same key as on GitHub.** By default Google makes keys of its own for a new app. Then an app from
GitHub and one from the store are two that do not update each other, and whoever changes over has to
uninstall first. So, before the first release goes to an open test or to production: *Protected with Play →
Play Store protection → Manage Play app signing → Change key*, *Provide a copy of your app signing key*.
The page gives you a small program (`pepk.jar`), a file with Google's key and a line to type; in it stand
`--keystore=libre-panel.keystore --alias=libre-panel`. It writes a zip that only Google can read, which
you upload on the same page. Afterwards *App signing key certificate* on it shows your `SHA256:`.

**5. The store's page** (*Grow users → Store presence → Main store listing*). Everything is in
`android/fastlane/metadata/android`, in English (`en-US`) and German (`de-DE`, added under *Manage
translations*): `title.txt`, `short_description.txt`, `full_description.txt`; in `images` the icon, the
feature graphic, the phone's pictures and those of a tablet (for 7 and 10 inches the same).
`python tools/android_pictures.py` makes the pictures anew. Category *Tools*. Website
`https://syntensa.github.io/libre-panel/`.

**6. App content** (*Monitor and improve → Policy and programs → App content*):

| Question | Answer |
|---|---|
| Privacy policy | `https://syntensa.github.io/libre-panel/android-privacy.html` |
| Ads | No |
| App access | *All or some functionality is restricted*, with the notes below |
| Content rating | category *Utility, productivity, communication or other*; every question *No* (no violence, no sexuality, no language, no drugs, no gambling; users do not talk to each other in it, it shares no location, sells nothing). It comes out as for everybody. |
| Target audience | 13 and older (younger ones bring rules for children's apps with them) |
| News, health, finance, government | No |
| Advertising ID | No |
| Data safety | below |

*App access*, as a note for the reviewers:

> The app is a display for the free program Libre Panel on the user's own Windows or Linux PC in the
> same home network. There are no accounts. Without a PC, tap "Demonstration without a PC" on the first
> screen: it runs the same renderer with sample readings, a tap shows the next screen, "Back" opens the
> menu. To try the whole app: install Libre Panel from https://syntensa.github.io/libre-panel/ on a PC
> in the same Wi-Fi, start it, open Settings, Panel, "Phone or tablet as a panel", "Show the code", and
> type the address and the code in the app.

*Data safety.* Nothing reaches the project or anybody else, but Google counts as *collected* whatever
leaves the device, "irrespective of whether data is transmitted to you or a third-party server", and
excepts only what is encrypted from end to end. What goes to the person's own PC is neither. So the
answer that says rather too much than too little:

| Question | Answer |
|---|---|
| Does the app collect or share any of the required user data types? | Yes |
| Is all of it encrypted in transit? | No |
| Can users ask for its deletion? | Yes (*Remove* in Libre Panel on their PC) |
| Which types | *App info and performance → Diagnostics* (pictures a second, what could not be drawn) and *Device or other IDs* (the key the PC gave the device) |
| For each | collected, not shared; not processed ephemerally; required; for *App functionality* |

**7. The test before the store.** A personal account must first run a closed test:
[12 testers for 14 days without a break](https://support.google.com/googleplay/android-developer/answer/14151465).

- *Test and release → Testing → Internal testing* first, for yourself: *Create new release*, upload the
  `.aab`, add your own address as a tester, open the link it gives you on your phone.
- Then *Closed testing → Alpha*: the same `.aab`, countries, and a list of testers' Google addresses.
  Each opens the link, taps *Become a tester* and stays one for the 14 days. Ask more than twelve
  (README, Discussions): one who leaves counts no longer. Google asks afterwards what they said, so
  collect that.
- After 14 days the dashboard has *Apply for production*. It asks how you tested and what came of it.

**8. Production.** *Test and release → Production → Create new release*, the newest `.aab`, the release
notes. Google looks at a first app for some days. Later versions: the workflow with *signed* ticked, on
the release's tag, then only this step.

**Apps from outside the store.** Since 30 September 2026 Android asks in some countries, and in 2027
everywhere, that the developer of an app is known to Google, for an APK from GitHub too
([developer verification](https://developer.android.com/developer-verification)). An app in Google Play
with the same key is registered by that. Without Google Play it takes an account of its own in the
*Android Developer Console*.

**F-Droid** builds apps itself from the source. The texts and pictures are laid out as it reads them
(in `android/fastlane`), the build needs nothing but the SDK and two builds are the same. It is not
offered there yet.

## Each year

- Google Play raises `targetSdkVersion` each August. For 37 (Android 17, presumably due on 31 August
  2027): `android/AndroidManifest.xml` and `SDK` in `android/build.py`; `build.py` adds the permission
  for the home network. Read what the new Android changes for apps made for it, and look at a run of the
  workflow on it.
- The versions and checksums in `DOWNLOADS` (`android/build.py`), when a tool is to be renewed.
