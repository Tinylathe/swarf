# Swarf

**See what fills your Windows PC.** Swarf reads a drive or a folder and shows it as a map of squares, growing while it reads. Every square is the same amount of space, so what looks big is big.

![Swarf showing a drive as squares, coloured by type](docs/map.png)

One small file, nothing to install. No account, no ads, no AI, no internet connection. Free and open source, by [Analemma](https://tinylathe.pages.dev/).

*Swarf* is the pile of chips a lathe leaves behind.

## Get it

1. Download **Swarf.exe** from the [latest release](https://github.com/Tinylathe/swarf/releases/latest).
2. Open it. To remove it later, delete the file: Swarf keeps no settings and leaves no files of its own.

It needs Windows 10 or 11, 64-bit. It has been tested on Windows 11 and Windows Server 2025, and not yet on Windows 10.

Windows may show a blue "Windows protected your PC" warning, because the program is not signed (a certificate costs money). Choose *More info*, then *Run anyway*, only if you downloaded it from this page or from [our site](https://tinylathe.pages.dev/swarf/). Each release also lists the SHA-256 of the file, which you can compare with `Get-FileHash Swarf.exe` in PowerShell.

## What it does

- **Map.** Folders and files as blocks of squares. Double-click a folder to open it, turn the wheel to go in and out.
- **Types.** How much is video, pictures, programs and so on, then by extension. Click one and only its squares stay lit.
- **Age.** Colours the map by when files last changed, so old and forgotten things stand out.
- **Largest.** The 200 largest files in the open folder.
- **Copies.** Finds files with exactly the same contents, from 1 MB. Tick what you don't need, or tick all but the oldest.
- **Delete, safely.** See below.

You can also drop a folder on the window, or start it with one: `Swarf.exe D:\Films`.

## Deleting

Swarf has one way to delete: to the Recycle Bin, after a question that lists what will go.

- It never deletes for good. Where Windows has no Recycle Bin (most USB sticks, network drives) or the item is too big for it, Swarf stops and the file stays. It checks the size of the bin first, because Windows deletes a file that doesn't fit for good.
- It refuses anything inside Windows, Program Files and other system folders, and your main folders themselves, such as Documents.
- Before a copy goes, it is compared once more with the one that stays, byte for byte. You can't tick every copy of a file.
- A file that changed since the scan stays, and so does a folder that now holds more or fewer files.

The space comes free when you empty the Recycle Bin.

## Keyboard

| Key | Does |
| --- | --- |
| Arrows | Move on the map, or in the list of largest files |
| Enter | Open the folder |
| Backspace | Go up one folder |
| Delete | Ask to move the selected item to the Recycle Bin |
| Tab | Go through the buttons and lists |
| Esc | Stop the scan, clear the filter or the selection |
| F5 | Scan again |
| Ctrl+O | Choose a folder |
| Ctrl+C | Copy the path |

## How fast

Swarf uses all processor cores and asks Windows for whole folders at a time.

| Windows Server 2025, 4 cores | Swarf | `dir /s` |
| --- | --- | --- |
| The Windows folder, 170,000 files, read before | 1.3 to 1.8 s | 4.7 to 6.4 s |

The first time, the disk decides: the slow cloud disk of that machine needed about a minute for the same folder.

A whole system drive on a laptop in daily use (Windows 11, Core i7-1365U, NVMe SSD) took 1 minute 43 seconds: 3.7 million files, 629 GB. You see the map grow while Swarf reads.

Swarf is one file of 0.6 MB. It uses 38 MB of memory at the start. With those 3.7 million files it used up to 622 MB while reading, and 380 MB after that.

## Good to know

- Sizes are the space files take on the disk, so they can differ a little from the length Explorer shows. Files that are only in the cloud count as nothing. A file with several names (a hard link) counts once.
- Swarf sees what your account may see. To include other people's folders, right-click `Swarf.exe` and choose *Run as administrator*. Restore points and some Windows files stay out of reach even then; Swarf tells you how much that is.
- Links to other folders are shown but not followed.
- It does not work with screen readers yet.
- Dark or light follows the setting in Windows.

## Privacy

Swarf reads names, sizes and dates. It reads the contents of files only when you press *Find copies*. It makes no network connections and writes no files. Windows itself remembers the name of every program you open, and may keep a small graphics cache for it.

## Build it yourself

You need [Rust](https://rustup.rs/) with the Visual Studio build tools.

```
cargo test --release
cargo build --release
```

The result is `target\release\Swarf.exe`. From Linux: install `mingw-w64`, add the target `x86_64-pc-windows-gnu`, and build with `--target x86_64-pc-windows-gnu`.

The only dependency is [`windows`](https://github.com/microsoft/windows-rs), Microsoft's own bindings to Windows. How the code is laid out:

| Part | Does |
| --- | --- |
| `src/scan.rs`, `src/tree.rs` | Read folders on several threads into a compact tree, 40 bytes per item |
| `src/map.rs` | Lay the tree out on a grid of squares and colour it |
| `src/dupes.rs` | Find copies |
| `src/guard.rs`, `src/recycle.rs` | Decide what may be deleted, and move it to the bin |
| `src/win/` | The window: input, drawing (Direct2D) and Windows itself |

## Licence

[MIT](LICENSE). The headings use STIX Two Text, under the [SIL Open Font License](assets/OFL-stix-two-text.txt).
