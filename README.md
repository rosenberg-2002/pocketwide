![Pocketwide: your phone's games, as wide as your monitor](assets/logo/banner.png)

# Pocketwide

**Your iPhone's screen on your Windows PC, with sound, over the USB cable, Wi-Fi or AirPlay.**
Made for playing iPhone games on a big monitor with a controller. Free, open source, and one file you just open.

> [!WARNING]
> **This is a beta.** It works on the one PC and the one iPhone it was made with, and nobody has tried it
> elsewhere yet. Expect rough edges, and please [tell us what you find](#help-with-the-beta).

- The phone's own resolution, up to 60 frames per second
- Sound through the PC
- Your mouse and keyboard can control the iPhone (Cable and Wi-Fi)
- **Check my setup** tests the PC and the iPhone and shows how to fix what is missing
- Light and dark, fullscreen, screenshots, and settings for the rest
- No app on the iPhone, no account, no ads, no tracking

![The start window, with an iPhone found over the cable](assets/screens/start.png)

## Contents

- [What you need](#what-you-need)
- [Download and open](#download-and-open)
- [First time: Cable](#first-time-cable)
- [First time: Wi-Fi](#first-time-wi-fi)
- [First time: AirPlay](#first-time-airplay)
- [Cable, Wi-Fi or AirPlay?](#cable-wi-fi-or-airplay)
- [Controls](#controls)
- [Settings](#settings)
- [Check my setup](#check-my-setup)
- [If something is wrong](#if-something-is-wrong)
- [What it cannot do](#what-it-cannot-do)
- [Privacy and removal](#privacy-and-removal)
- [Help with the beta](#help-with-the-beta)
- [For developers](#for-developers)
- [Thanks](#thanks)
- [Licence](#licence)

## What you need

| | Cable | Wi-Fi | AirPlay |
|---|---|---|---|
| Windows 10 or 11, 64-bit | Yes | Yes | Yes |
| iPhone on **iOS 27 or later** | Yes | Yes | No |
| The iPhone's USB cable | Always | The first time | No |
| **Developer Mode** on the iPhone | Yes | Yes | No |
| [Apple Devices](https://apps.microsoft.com/detail/9NP83LWLPZ9K), free, from the Microsoft Store | Yes | For the first time | No |
| [HEVC Video Extensions](https://apps.microsoft.com/detail/9NMZLZ57R3T7) from the Microsoft Store | Yes | Yes | Better with it |
| PC and iPhone on the same network | No | Yes | Yes |

Many PCs already have HEVC Video Extensions; otherwise it costs US$0.99 or similar. You do not have to
find out yourself: **Check my setup** in the app shows what is missing and links to it.

Tested so far: one PC with Windows 11, and one iPhone 15 with iOS 27.3.1.

## Download and open

1. Download `Pocketwide.exe` from the [releases page](https://github.com/rosenberg-2002/pocketwide/releases).
2. Put it anywhere, for example on the desktop. There is nothing to install and it needs no other file.
3. Open it. If Windows says "Windows protected your PC", that is because the app has no paid
   signature. Choose **More info > Run anyway** only if you downloaded it from this page.

On a work PC, the company may block unknown apps, the Microsoft Store or phones over USB. Then ask
whoever manages the PC; the app cannot get around that.

## First time: Cable

The app shows each of these steps when it is needed, and goes on by itself once it is done.

1. Install **Apple Devices** from the Microsoft Store, open it, and leave it running.
2. Choose **Cable** in Pocketwide and plug in the iPhone.
3. Unlock the iPhone, tap **Trust** and type your passcode.
4. Turn on **Developer Mode**: on the iPhone, Settings > Privacy & Security, at the very bottom. The
   iPhone restarts. Unlock it and tap **Turn On**. Apple only lets an app show the screen when this is on.
   No Developer Mode in the list? It shows up after the iPhone was connected once with Pocketwide open.
5. Your iPhone shows up in the list. Press **Start**. The first start downloads about 20 MB, so the PC
   must be online.

Developer Mode lowers some of the iPhone's protections. Turn it off again if you stop using the app.

Each new PC needs steps 1 to 3 again. Developer Mode stays on.

## First time: Wi-Fi

1. Make sure **Cable** works on this PC.
2. Put the PC and the iPhone on the same Wi-Fi, choose **Wi-Fi**, and press **Start** with the cable
   still in. This makes a key for this PC.
3. Next time, no cable: open Pocketwide, choose **Wi-Fi**, unlock the iPhone, press **Start**.

## First time: AirPlay

1. Put the PC and the iPhone on the same Wi-Fi and choose **AirPlay** in Pocketwide.
2. When Windows asks whether Pocketwide may use the network, choose **Allow**.
3. On the iPhone, swipe down from the top right corner, tap **Screen Mirroring** (two overlapping
   rectangles) and tap **Pocketwide**, or the name you gave it in Settings.
4. The iPhone shows up in Pocketwide. Press **Start**.

**Disconnect** in the bar over the picture ends the sharing for all three. Closing the window does too.

For games, connect the controller to the iPhone (Settings > Bluetooth), not to the PC.

## Cable, Wi-Fi or AirPlay?

| | Cable | Wi-Fi | AirPlay |
|---|---|---|---|
| Best for | Games | Slower games, videos | Watching, older iOS |
| Touch until the changed picture reaches the PC | 65 ms | 71 ms | 69 ms |
| Slowest 1 in 10 | 72 ms or more | 79 ms or more | 128 ms or more |
| Slowest of 60 | 80 ms | 85 ms | 174 ms |
| Control from the PC | Yes | Yes | No |
| Battery | Charges | Drains | Drains |
| Setup | Once | Cable once, then the same Wi-Fi | None on the iPhone |

Measured with 60 touches each on an iPhone 15 (iOS 27.3.1) and good 5 GHz Wi-Fi 6. Most of that time
is the iPhone reacting and drawing. Decoding (about 9 ms), your monitor and a Bluetooth controller
add to it. Weak or busy Wi-Fi will be worse. No heavy game has been measured yet.

## Controls

Move the mouse over the picture to see them.

| Key | |
|---|---|
| F11 or double-click | Fullscreen; Esc leaves it |
| Up, Down or mouse wheel | Volume |
| M | Mute |
| R | Turn the picture |
| S | Screenshot, saved in Pictures > Pocketwide unless you choose another folder |
| F8 | Control the iPhone, or stop |

While you control the iPhone, a click is a tap, dragging swipes, the right button goes Home, and the
keyboard types on the iPhone. The keys above then go to the iPhone too, except F8 and F11.

## Settings

![The settings page](assets/screens/settings.png)

**Settings** in the start window has these. Changes are saved at once.

- **General**: light or dark, which way the app opens with, start by itself when your iPhone is the only one found, and the name AirPlay shows on the iPhone
- **Picture**: quality, start in fullscreen, least delay in fullscreen, keep on top, frame rate
- **Sound**: volume and mute, only for Pocketwide
- **Controls**: how soon the buttons hide, control the iPhone from the start, direction and speed of the mouse wheel
- **Shortcut keys**: the list above
- **Screenshots**: the folder
- **About**: log file, licences, forget paired iPhones, reset all settings

The menu over the picture has the ones you need while you stream.

## Check my setup

The button in the start window tests this PC and the iPhone and lists what is ready for each of the
three ways. What is missing has a button that opens the right page or shows the steps. It changes nothing.

![The setup check, with two things to fix](assets/screens/check.png)

| It checks | Needed for |
|---|---|
| Windows version, graphics card, sound | All |
| Video add-on (HEVC Video Extensions) | Cable and Wi-Fi; AirPlay works without it |
| Apple's cable driver, plugged in, trusts this PC, iOS 27, Developer Mode, Apple's developer files | Cable, and Wi-Fi the first time |
| Network connection | Wi-Fi and AirPlay |
| Wi-Fi set up, found on this Wi-Fi | Wi-Fi |
| Windows Firewall | AirPlay |

**Save log file** on that page checks all three ways again, looks closer, and writes the reasons to
`Pocketwide-scan.txt` on your desktop. It takes 10 seconds to a minute. For this it asks Windows about the network cards, the
firewall and Apple devices on USB, checks that GitHub and Apple's server for the first setup can be reached, and turns
the AirPlay receiver on for a moment, so Windows Firewall may ask. Names, serial numbers, network names and addresses
are taken out. Still, read it before you share it.

## If something is wrong

Start with **Check my setup**. Then:

| What you see | What to do |
|---|---|
| The iPhone does not show up with the cable | Unlock it, open Apple Devices, and plug the cable in again. Use the port on the PC itself, not a hub. Some cables only charge |
| "Tap Trust" stays | Unplug the cable, plug it in again and look at the iPhone |
| Not found on Wi-Fi | Both must be on the same network. Guest, office and public networks often block this, and so do VPNs. Plugging in the cable once repeats the setup |
| No Pocketwide under Screen Mirroring | As above, and Windows Firewall must allow Pocketwide. If you once chose Cancel there, **Check my setup** opens the page to change it |
| Wi-Fi or AirPlay stutters | Choose *Lighter* under Settings, move closer to the router, or use the cable |
| No sound | Look at the volume and Mute in Pocketwide, then at the PC's own volume |
| A video app shows black | Some apps block screen sharing for their films |
| The picture is on its side | Press **R**. If a game does not turn, turn off the rotation lock on the iPhone |
| "This PC can't keep up" | Choose *Lighter* under Settings > Picture, close other programs, or update the graphics driver |
| The iPhone gets hot | Streaming makes the phone work harder, and *Lighter* hardly changes that. Charge it before you play, take the case off, turn the brightness down and take breaks. A hot iPhone slows down, and then the frame rate drops too. With the cable in, Pocketwide tells you when the phone limits charging because of heat |
| "Something went wrong and Pocketwide has to close" | Choose **Yes** to see the log, and [report it](#help-with-the-beta) |
| "Pocketwide can't show a picture with this PC's graphics card" | Update the graphics driver. It needs a real graphics card with DirectX 11, so it does not run in most virtual machines |
| It asks for the Media Feature Pack | Windows N editions come without video support. It is free, and the app opens the right page |

Anything else: **Settings > About > Report a problem** opens the log and the page to report it. Look through it before you send it to
someone, as it can hold the names of your devices.

## What it cannot do

- Show the picture with no delay at all. The table above has the measured times.
- Show more frames than the app on the iPhone draws. The number goes down when little moves, and some apps draw 30 times a second.
- Show or control the iPhone while its screen is off. The iPhone stops sending the picture when it locks.
- Keep the iPhone cool. It has to record and send its screen: on an iPhone 15 with a simple game, streaming raised the power use from about 2 to 3 watts or more.
- Go above 60 frames per second, also on iPhones with a 120 Hz screen.
- Control the iPhone over AirPlay. Apple only allows watching there.
- Pass a controller from the PC to the iPhone.
- Show more than one iPhone at a time.
- Hide the Dynamic Island. The iPhone sends the picture with it.

## Privacy and removal

Picture, sound and touches go straight between the iPhone and the PC. Pocketwide has no account, no
ads and no tracking. It goes online the first time, and again
if a newer iOS needs newer files, to download Apple's screen tool from
[a public copy on GitHub](https://github.com/doronz88/DeveloperDiskImage), and asks Apple to sign it
for your iPhone. **Save log file** only checks that both can be reached. It does not look for new versions: **Settings > About > New versions** opens the page that has them.

Everything it keeps is in `%LOCALAPPDATA%\Pocketwide`:

- `settings.txt`: your settings
- `log.txt` and `log-before.txt`: what happened this time and the time before
- `*.plist` and `*.name`: the key and name of each iPhone set up for Wi-Fi
- `airplay.txt`: this PC's own key for AirPlay
- `ddi`: Apple's screen tool, 20 MB
- `licences.txt`: made when you press **Licences**

**Do not share that folder.** With the key in it, someone on your network could reach your iPhone.

To remove everything, choose **Settings > About > Forget** and delete the exe and that folder.
Screenshots stay where they are. On the iPhone, turn off Developer Mode. To make it ask every PC for trust
again: Settings > General > Transfer or Reset iPhone > Reset > Reset Location & Privacy.

## Help with the beta

You do not need to write code to help.

- **Tell us whether it works for you.** Open an [issue](https://github.com/rosenberg-2002/pocketwide/issues)
  with your iPhone model, iOS version, Windows version, graphics card, and which of the three ways you used.
- **Report a problem.** Say what you did, what you expected and what happened. The file from
  **Check my setup > Save log file** helps a lot. Read the log before you attach it, as it can hold device names. Never attach the
  `.plist` files or `airplay.txt`: they are keys.
- **Suggest something.** Say what you want to do, not only which button you want.

Not tested yet, so reports about these help most:

- Windows 10, and graphics cards other than AMD Radeon and NVIDIA RTX 30
- iPhones other than the iPhone 15, and any iPad
- A long Apple Arcade game with a controller
- Holding the phone sideways, both ways round
- Wi-Fi with the cable unplugged from the start
- The first setup on a PC that never had an iPhone connected

Code is welcome too. For anything bigger than a fix, open an issue first so nobody works for nothing. Keep
changes small, run `sh build.sh test --release`, and say in the pull request what you tried on a real iPhone.

## For developers

Needs Windows, Git, [Strawberry Perl](https://strawberryperl.com) for `gcc`, `gmake` and `windres` (all three
must be on PATH), and Rust with the GNU target. `build.sh` looks for Rust inside this folder, so the PC's own
setup stays as it is. In Git Bash, with `rustup-init.exe` from [rustup.rs](https://rustup.rs) in this folder:

    export RUSTUP_HOME="$PWD/.toolchain/rustup" CARGO_HOME="$PWD/.toolchain/cargo"
    ./rustup-init.exe -y --no-modify-path --default-host x86_64-pc-windows-gnu
    sh native/build-ffmpeg.sh      # once, a few minutes
    sh build.sh build --release    # target/release/pocketwide.exe
    sh build.sh test --release

`--cable`, `--wifi` or `--airplay` opens that way, and `--stats` prints resolution, frame rate and timing. Without a phone, `sh build.sh test --release bench -- --ignored --nocapture` measures the way from a frame's arrival to the monitor.
In `src`:

- `phone.rs`: finds the phone, sets it up, and starts the stream Xcode uses to show a phone
- `wifi.rs`: finds it on the network
- `airplay/`, `air.rs`: the AirPlay receiver
- `check.rs`: what **Check my setup** tests
- `control.rs`: mouse and keyboard to touches and keys
- `video.rs`: decodes on the GPU and shows each picture as it arrives, without a queue
- `audio.rs`: decodes and plays the sound with the shortest queue that has no gaps
- `art.rs`: the drawings. `design/` has the design they follow
- `ui.rs`, `ui/prefs.rs`, `main.rs`, `settings.rs`: the controls, the settings page, the window, what it remembers

After changing `Cargo.toml`, run `native/licences.py` again; it says how at the top.

## Thanks

- [ZenLink](https://github.com/zenvyzenshiro/zenlink) by Zenvy Zenshiro: the AirPlay receiver, and how to decode with little delay
- [Mirrow](https://github.com/phanhuynh2606/mirrow): parts of the way to the iPhone's screen
- [idevice](https://github.com/jkcoxson/idevice) by Jackson Coxson: talking to the iPhone
- [UxPlay](https://github.com/FDH2/UxPlay), shairplay and playfair: AirPlay itself
- [FFmpeg](https://ffmpeg.org): the sound decoder
- [DeveloperDiskImage](https://github.com/doronz88/DeveloperDiskImage) by doronz88: where Apple's screen tool is downloaded from

## Licence

GPL-3.0-only. Parts follow [ZenLink](https://github.com/zenvyzenshiro/zenlink) and
[Mirrow](https://github.com/phanhuynh2606/mirrow) (GPL-3.0) and
[idevice](https://github.com/jkcoxson/idevice) (MIT). Sound is decoded by
[FFmpeg](https://ffmpeg.org) 9.0.2 (LGPL-2.1 or later), unchanged and with only its AAC decoder built
in; `native/build-ffmpeg.sh` fetches the source and shows how. `native/playfair` is GPL-3.0. The test sound
`native/tones.zlau` is ZenLink's. `licenses` has the texts for everything inside the exe, and so does
**Settings > About > Licences**.

The fonts are Gabarito and Figtree (SIL Open Font License).

Pocketwide comes without any warranty. It is not made or approved by Apple. iPhone, AirPlay and Apple Arcade are
trademarks of Apple Inc.
