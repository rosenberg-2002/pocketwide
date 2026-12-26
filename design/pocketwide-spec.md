# Pocketwide redesign: build spec

Units are 1/96 inch. The mockup is the reference for layout; every SVG path is in `pocketwide-mockup-source.html` next to this file (template `t-App`).

## Principles
- One start window replaces Home, List, Busy and Help. The three ways are always visible, so there is no Back button outside the stream.
- Each way has its own colour, which fills the stage and marks what is active over the stream.
- Flat fills only. No blur, shadows or gradients over video.
- Follow the Windows app theme unless Settings says Light or Dark. Tint the native title bar with the rail colour (DWMWA_CAPTION_COLOR, Windows 11; leave it default on Windows 10).

## Colours
| Use | Light | Dark |
|---|---|---|
| Rail, title bar | #FFFFFF | #17161A |
| Text on rail / secondary | #17161A / #5E5B66 | #FAF8F5 / #B3AFBC |
| Stage: Cable / Wi-Fi / AirPlay | #FF7A5C / #6BB8FF / #FFCB45 | #54200F / #12365C / #4A3705 |
| Text on stage | #17161A | #FFF8F2 |
| Phone card / its text / secondary | #FFFFFF / #17161A / #5E5B66 | #17161A / #FAF8F5 / #B3AFBC |
| Main button / its text | #17161A / #FFFFFF | way's bright colour / #17161A |
| Drawing outline | #17161A | way's bright colour |

Over the stream, in both themes: panels #17161A (dock 94%, side buttons 92%, frame rate 88%, menu and messages 100%), text #FFFFFF, secondary #C4C0CC, disabled #8F8B98, active = way's bright colour with #17161A text.

## Type
Embed Gabarito Bold and Figtree Regular, SemiBold and Bold (both SIL Open Font License; add the licence texts). Fall back to Segoe UI.
- Stage title: Gabarito Bold 32, narrow 26, line height 1.08
- Way name 20, narrow 16; phone name 19; error card title 25 (all Gabarito Bold)
- Steps 16; body 15; secondary 14; small print 13; dock labels 12 SemiBold

## Start window
Wide (inside width 720 or more): rail 290 at left, stage fills the rest.
- Rail padding: 22 top and bottom, 20 left, 0 right. Logo 44 plus name, 26 below.
- Way row: at least 92 high, 6 apart, icon 32, gap 14, one name and a one-line description. The selected row is filled with the stage colour, has radius 18 on the left corners only, and touches the stage, so both read as one shape.
- Rail bottom: "Cable and Wi-Fi need iOS 27 or later." 13.
- Stage padding 26 / 36 / 30.

Narrow (under 720): ways become three equal tabs on top, 52 high, icon 20 plus name, radius 16 on the top corners. Stage padding 16 / 20 / 22.

Stage states:
| State | Picture | Title | Below |
|---|---|---|---|
| Searching | dashed phone outline | Looking for your iPhone… | one hint line |
| Found | phone with picture, monitor dark | Your iPhone is here (several: Choose your iPhone) | phone cards |
| Starting | monitor lights up too | Starting… | hint, Cancel |
| Setup or nothing found | help picture 210 x 400 at right, only when 900 or wider | see mockup | numbered steps, main button if any |

- The picture shows the way: cable, waves, or a beam. It takes the free height, 130 to 330, and shrinks first.
- Phone card: at least 76 high, radius 18, 14 apart. The whole card is the click target; "Start" is a 48 high label in it. Streaming starts only from this click.
- Step number: 28 square, radius 9. Steps 14 apart.
- Cable setup shows progress: Apple's app, Plug in, Trust, Developer Mode. Bar 7 high, radius 4; done and current full, later ones 22% opacity.
- If the content is taller than the window, scroll the stage. Text must never be cut off at 340 x 560.

## Stream
Dock: 12 from the bottom, centred, radius 20, padding 6. It hides 3 s after the mouse stops (Settings: 1.5, 3 or 6 s).
- Wide (740 or more): one row, 720 wide. Disconnect, mute, volume, then Control, Turn, Photo, Settings, Fullscreen, each 68 x 54 with an icon of 22 and a label under it.
- Narrow: two rows, width = window minus 16, at most 360. Row 1: Disconnect, mute, volume. Row 2: the five tools, equal widths.
- Disconnect: white, 48 high, radius 14, text #17161A. It ends the stream and returns to the phone list.
- Settings menu: 312 wide, radius 20, padding 16, just above the dock at its right edge, with a close button. Best / Lighter switch, Keep window on top, Show frame rate. With AirPlay, one line of text replaces the quality switch.
- No room for both (picture under 380 high with one row, under 440 with two): the menu replaces the dock and drops the quality hint.
- Control on: the dock goes away; two buttons at the right edge, 68 wide: Stop (filled) and Home. First message: "Your mouse is now a finger. F8 to stop."
- AirPlay: Control is grey. Clicking it says "AirPlay only sends picture and sound. Use Cable or Wi-Fi to control the phone."
- Locked, or connection lost: keep the last picture at 28% opacity on black, with a card at most 400 wide, radius 22, padding 26, and "Back to phone list".

## States for every control
- Hover: mix 8% of the text colour into the fill; transparent buttons get white at 14%.
- Pressed: 16%, and 22% for transparent ones.
- Keyboard focus: outline 3, offset 2. #17161A on light stages, #FFFFFF on dark stages and over the stream.
- Motion, outside the stream only: way change and monitor lighting up, 160 ms ease-out. None if Windows animations are off.

## Logo and icon: Peek (chosen 2026-12-24)
Files are in `logo/` next to this file.
- `icon.ico`: exe and window icon, 16 to 256. Sizes up to 32 use a simpler drawing.
- `peek.svg` for 33 units and larger, `peek-small.svg` below that.
- `name-dark.svg` on light, `name-white.svg` on dark. These are outlines, so no font is needed. They replace the app name text in the rail: icon 44, gap 12, name up to 200 wide.
- `peek-asleep.svg` on the "Your iPhone is locked" card and `peek-lost.svg` on "Connection lost", 84 square, above the title. Leave them out when the picture is under 364 high.
- `peek-searching.svg` is spare. `banner.png` and `logo-512.png` are for the README and the download page.
- Colours: body #FF6A48, pocket #3658C8, stitches #FFCB45, eyes #17161A.

## Check my setup
Button "Check my setup":
- Wide: rail bottom, above the Settings button, full rail width minus 20 at right. 48 high, radius 14, outline 2 (#C9C5CF light, #57545F dark), icon 22.
- Narrow: under the phone cards or the searching text, side by side with Settings (8 apart, padding 12, icon gap 8, wraps if needed), outline in the stage's text colour. Not shown while starting.

It opens the results in the stage. Run all checks for all three ways at once, so changing way only changes what is shown.

Per-way summary: in the rail, each way's icon becomes a status icon and its description becomes "Ready", "2 things to fix", "Plug in your iPhone to check", "This PC is ready" (AirPlay) or "Checking…". In narrow tabs only the icon changes.

Results, top to bottom, 14 apart:
1. Title and one line: Checking… / N things to fix / This PC is ready / Ready to stream.
2. One card per problem: at least 60 high, radius 16, 8 apart, name 17 Gabarito, fix line 14, button 44 high at right.
3. Two cards, "This PC" and "Your iPhone": side by side when wide, stacked when narrow, 10 apart, radius 16. Rows are icon 22 plus name 15, 30 high, in a fixed order. A small second line (13) appears only for notes.
4. "Back to phone list" (or "Choose your phone" when all is ready) and "Check again", 48 high.
At 960 x 640 two problems fit without scrolling. Otherwise scroll the stage.

| State | Icon | Light | Dark |
|---|---|---|---|
| Ready | filled circle, tick | #1F6FC4, white mark | #6BB8FF, #17161A mark |
| Needs action | filled circle, ! | #C2300F, white mark | #FFCB45, #17161A mark |
| Note, streaming still works | outline circle, i | #5E5B66 | #B3AFBC |
| Can't tell yet | outline circle, dash | #5E5B66 | #B3AFBC |
| Checking | dashed circle | #5E5B66 | #B3AFBC |

| Row | Shown for | When it isn't ready | Button |
|---|---|---|---|
| Windows version | all | This Windows is too old. Run Windows Update. | |
| Graphics card | all | Update the graphics driver. | |
| Video add-on | all | Missing. Costs US$0.99 in the Microsoft Store. AirPlay: note, "Missing, but AirPlay works without it" | Get it |
| Apple's cable driver | Cable, and Wi-Fi until it is set up | Comes with Apple's free Apple Devices app. | Get it |
| Sound | all | note: No speakers found, so no sound | |
| Network connection | Wi-Fi, AirPlay | Connect this PC to your home network. | |
| Windows Firewall | AirPlay | It blocks iPhones from reaching Pocketwide. Not asked yet: note, "Windows will ask. Choose Allow." | Allow |
| Plugged in | Cable, and Wi-Fi until it is set up | Connect the iPhone with its cable. | |
| Unlocked and trusts this PC | Cable, Wi-Fi | Tap Trust on the iPhone. | Show how |
| iOS 27 or later | Cable, Wi-Fi | Update it in Settings, General, Software Update. | |
| Developer Mode | Cable, Wi-Fi | It's off. Turn it on in the iPhone's settings. | Show how |
| Apple's developer files | Cable, Wi-Fi | note: Pocketwide adds them when you start | |
| Wi-Fi set up | Wi-Fi | Plug in the cable once to set it up. | Show how |
| Found on this Wi-Fi | Wi-Fi | Not on the same Wi-Fi as this PC. | Show how |
| Screen Mirroring | AirPlay | always "can't tell yet": Known once you pick Pocketwide on the iPhone | |

- "Show how" opens the matching setup page. When that is solved, return to the results and check again.
- With no phone found, "Plugged in" and the other iPhone rows show "can't tell yet", not a problem, and the line says "Plug in your iPhone to check the rest."
- "Ready to stream" adds "How smooth it runs shows once you stream."

## Settings
**Opening it.** A "Settings" button, same style as "Check my setup". Wide: 8 below it, then the iOS line 12 below that; hide the iOS line when the window is under 610 high. Narrow: beside it. Not available while streaming.

**Layout, wide.** The rail changes to "Back" (48 high, arrow 24) and seven sections: General, Picture, Sound, Controls, Shortcut keys, Screenshots, About. Rows 52 high, 4 apart, icon 24, name Gabarito 18. The selected row joins the stage, like the ways do. The stage shows that section only.

**Layout, narrow.** Top bar with "Back" and "Settings" (Gabarito 20). All seven sections follow on one scrolling page, 30 apart, section titles 24. Stage padding 20 / 16 / 24.

**Rows.** White or dark cards, radius 18, side padding 18, 14 apart. A row is at least 68 high (shortcut rows 52): name 15 bold, help line 14, control at right, hairline between rows. When the control doesn't fit, it goes under the text.

| Use | Light | Dark |
|---|---|---|
| Settings stage, choice background | #ECE9EF | #2B2930 |
| Selected choice, switch on, slider | #17161A, white text | #FAF8F5, #17161A text |
| Hairline / outline / switch-off edge and knob | #E7E5EA / #C9C5CF / #77737F | #34323A / #57545F / #8F8B98 |

Controls: choice buttons 40 high in a 3 padded track, radius 13. Switch 52 x 30, click area 56 x 44. Theme tiles: three equal, small window drawing, 3 outline when selected. No way colours on this page, except in the theme tiles.

**Behaviour.** Every change applies and is saved at once; there is no Save button. Esc or Back returns to the home screen. Quality, on top, frame rate, volume and mute are the same values as in the stream's own controls. The stream's small menu stays as it is.

| Section | Setting | Choices (first is the default) | Help line |
|---|---|---|---|
| General | Theme | Match Windows, Light, Dark. Shown as Light, Dark, Match Windows | |
| | Open with | Last used, Cable, Wi-Fi, AirPlay | |
| | Start by itself | off, on | When your iPhone is the only one found. |
| | Name on your iPhone | text, "Pocketwide", 24 characters at most; empty means Pocketwide | Shown in Screen Mirroring, for AirPlay. |
| Picture | Picture quality | Best, Lighter | Best: Sharpest. For Cable and good Wi-Fi. Lighter: For when it stutters. Fast scenes look softer. |
| | Start the stream in | A window, Fullscreen | |
| | Least delay in fullscreen | off, on | Doesn’t wait for the monitor. A line may flash across fast scenes, unless FreeSync or G-Sync is on. |
| | Keep window on top | off, on | Stays in front of other windows while you stream. |
| | Show frame rate | off, on | A small number in the corner of the picture. |
| Sound | Volume | 0 to 100, 100 | Only Pocketwide, not the rest of the PC. |
| | Mute | off, on | |
| | Play sound on (optional, leave the row out if not built) | Same as Windows, then each output device | |
| Controls | Hide the buttons | Normal 3 s, Quickly 1.5 s, Slowly 6 s. Shown as Quickly, Normal, Slowly | The bar over the picture. Move the mouse to show it. |
| Controls, card "Controlling the phone" (Works with Cable and Wi-Fi.) | Turn control on when a stream starts | off, on | |
| | Mouse wheel moves | Like on a PC, Like a finger | |
| | Scroll speed | Normal, Slow, Fast. Shown as Slow, Normal, Fast | |
| Screenshots | Save screenshots in | Open, Change (Windows folder picker) | the folder's path, shortened in the middle |
| About | Peek 84, "Pocketwide" and the version, "Free and open source" | | |
| | New versions | Open the page | Pocketwide doesn’t look for them by itself. |
| | Report a problem | Log file, Report | On GitHub. Add the log file to it. |
| | Licences | Show | The free software inside Pocketwide. |
| | Forget paired iPhones | Forget | |
| | Reset all settings | Reset | |

- **Start by itself** acts only on a known iPhone, and only when the app opens or the way changes. Never after Disconnect or after closing Settings, or the stream would restart at once.
- **Shortcut keys** is a list to read, not to change: F11 or double-click fullscreen, Esc leaves it, F8 control, up and down volume, M mute, R turn, S screenshot. A second card says: "While you control the phone. Your keys go to the iPhone. F8 and F11 still work here."
- **Forget and Reset ask first**, in the same row: "Forget all iPhones? Wi-Fi then needs the cable once more." with Keep / Forget, and "Reset every setting? Your iPhones stay paired." with Keep / Reset. Afterwards the row says "No iPhones are paired now." or "All settings are back to normal."
- **Turn control on when a stream starts** does nothing with AirPlay, and shows no message there.
