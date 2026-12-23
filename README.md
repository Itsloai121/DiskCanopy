<div align="center">

<img src="assets/banner.svg" alt="DiskCanopy: See what fills your disk, in seconds." width="100%">

<br>

**A small, fast app for Windows, macOS and Linux that shows which folders and files use up your disk, and helps you clean up safely.**

![Rust](https://img.shields.io/badge/Rust-2024-B7410E?style=for-the-badge) ![Platform](https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-0F766E?style=for-the-badge) ![Version](https://img.shields.io/badge/version-2.0.0-7C3AED?style=for-the-badge) ![Tests](https://img.shields.io/github/actions/workflow/status/Itsloai121/DiskCanopy/build.yml?branch=main&label=tests&style=for-the-badge) ![License](https://img.shields.io/badge/license-All%20Rights%20Reserved-B45309?style=for-the-badge)

| 3.6 seconds | 5 MB | 3 systems | 0 |
|:---:|:---:|:---:|:---:|
| to scan 1.37 million<br>files and folders | program,<br>no installer | Windows, macOS<br>and Linux | bytes sent to<br>the internet |

[Introduction](#-part-1--introduction) · [Use it safely](#-part-2--how-to-use-it-and-run-it-safely) · [How it works](#-part-3--deep-dive-how-it-works) · [Security & scope](#-part-4--security-scope--metadata)

<img src="assets/demo.gif" alt="DiskCanopy shows a drive as coloured blocks, opens a folder, draws a chart, lists the largest files, searches and shows a year of history" width="85%">

<sub>All pictures use a made-up example drive.</sub>

</div>

---

## 💡 Part 1 · Introduction

### The problem

Your computer tells you that a disk is full, but not **why**. Checking the size of every folder one by one takes forever.

### The idea

DiskCanopy reads the whole drive once, adds up every folder, and shows the result as a sorted list next to a picture. The biggest things are on top of the list and are the biggest blocks in the picture, so you find them without searching.

<img src="assets/how-it-helps.svg" alt="First the disk is only full, then every folder is added up, then the biggest file stands out" width="100%">

**How to read the picture:** it is called a *treemap*. Every block is one file. The bigger the block, the more space it takes. Blocks in the same folder sit together, and the colour tells you the kind of file: blue is video, orange is images, pink is archives.

| What you get | Why it helps |
|---|---|
| **Folder tree** with size, size on disk, percent, files and dates | The biggest folder is always on top |
| **Treemap**: the whole drive as one picture | One huge forgotten file stands out at once |
| **Chart** and **Contents** | Compare the folders next to each other |
| **Types**, **Age** and **Largest** | Find old videos, big archives and things you never open |
| **Duplicates** | Finds files that are exactly the same, and can tick the extra copies while keeping one |
| **Owners** | Shows which user account the space belongs to |
| **Search** with filters such as `size:>1gb older:1y` | Finds exactly the files you mean |
| **History** and **Compare** | Shows what grew since an earlier scan |
| **Export** to CSV, HTML, XML or text | Use the numbers in Excel or share a report |

### The goal

> Answer "where did my space go?" in a few seconds, without slowing the computer down and without ever deleting something by surprise.

<details>
<summary><b>How it compares with WinDirStat and TreeSize</b></summary>

<br>

| | DiskCanopy | WinDirStat | TreeSize Professional |
|---|:---:|:---:|:---:|
| Runs on | Windows, macOS, Linux | Windows | Windows |
| Price for personal use | Free | Free | From 41 € a year |
| Treemap and duplicate finder | ✅ | ✅ | ✅ |
| Phones (MTP) | ❌ | ✅ | ✅ |
| Cloud storage such as Google Drive or S3 | ❌ | ❌ | ✅ |
| Open source | ❌ | ✅ | ❌ |

<sub>Checked December 2026 from [windirstat.net](https://windirstat.net/) and [the TreeSize editions page](https://www.jam-software.com/treesize/editions.shtml).</sub>

</details>

<details>
<summary><b>More pictures: dark, light, chart, file types, history</b></summary>

<br>

**Dark theme**

<img src="assets/screenshot-dark.png" alt="A folder tree on the left and a coloured treemap on the right" width="100%">

**Light theme**

<img src="assets/screenshot-light.png" alt="The same view in the light theme" width="100%">

**Chart**

<img src="assets/screenshot-chart.png" alt="A donut chart of the folders on the example drive" width="100%">

**File types**

<img src="assets/screenshot-types.png" alt="A list of file types with their size, share and number of files" width="100%">

**History**

<img src="assets/screenshot-history.png" alt="A line that shows how the drive grew over a year" width="100%">

</details>

---

## 🚀 Part 2 · How to use it and run it safely

### Download and start it

Get the file for your system from the **[Releases page](https://github.com/Itsloai121/DiskCanopy/releases/latest)**. There is no installer.

| System | File | How to start it |
|---|---|---|
| **Windows** 10 or 11, 64-bit | `…-windows-x64.zip` | Unpack it and double-click `DiskCanopy.exe` |
| **macOS** 11 or newer, Intel and Apple chips | `…-macos.zip` | Unpack it and open `DiskCanopy.app` |
| **Linux**, 64-bit Intel or AMD, from about 2022 on (glibc 2.35) | `…-linux-x64.tar.gz` | Unpack it and run `./DiskCanopy` in its folder |

> [!NOTE]
> The app has no paid signature, so your system warns you the first time.
> **Windows:** click **More info**, then **Run anyway**. **macOS:** try to open it once, then go to **System Settings → Privacy & Security** and click **Open Anyway**.

You should see the question **"What is taking up your space?"** and your drives below it. Click a drive. The list and the picture fill in while it scans, so you can look around right away.

<details>
<summary><b>Check that your download is the real one</b></summary>

<br>

Each release has a file `SHA256SUMS.txt` with a fingerprint for every download. Work out the fingerprint of your file and compare the two. They must be the same.

Windows:

```powershell
Get-FileHash .\DiskCanopy-2.0.0-windows-x64.zip -Algorithm SHA256
```

macOS and Linux:

```bash
shasum -a 256 DiskCanopy-2.0.0-*
```

You should see a line of 64 letters and digits for the file.

</details>

### Your first clean-up

1. **Scan** your drive and look at the top of the list. That's where most of your space is.
2. **Go deeper.** Double-click a folder in the list to open it, or a block in the picture to step into it. `Backspace` goes back up.
3. **Check what you found.** Right-click anything to open it, show it in its folder or copy its path.
4. **Look at Largest, Age and Duplicates.** They find the files that are easiest to let go of.
5. **Delete only what you recognise.** Press `Del`, read the question, then confirm.

### Run it safely

> [!WARNING]
> Looking is always safe, but **deleting is real**. `Del` moves things to the Recycle Bin or Trash after asking you. `Shift+Del` deletes for good and can't be undone. Don't delete a file if you don't know what it is, even when it is large.

- ✅ Prefer the Recycle Bin or Trash. The space becomes free once you empty it, so you still have time to change your mind.
- ✅ Remove programs the way your system wants it, instead of deleting their folders.

> [!TIP]
> Save a scan today (`Ctrl+S`). Next month, **More → Compare with a saved scan** shows exactly what grew.

<details>
<summary><b>Useful keys</b> (on a Mac, use Cmd instead of Ctrl)</summary>

<br>

| Key | What it does | Key | What it does |
|---|---|---|---|
| `Ctrl+O` | Choose a folder | `Ctrl+1` … `Ctrl+0` | Switch views |
| `F5` | Scan again | `Shift+F5` | Scan only the selected folder again |
| `Esc` | Stop scanning | `Ctrl+F` | Search |
| `Backspace` | Up one folder | `Alt+Left` | Back |
| `Del` | Move to the Recycle Bin or Trash | `Ctrl+S` | Save the scan |
| `Ctrl+E` | Export | `F1` | All shortcuts |

</details>

<details>
<summary><b>Search examples</b></summary>

<br>

| Type this | To find |
|---|---|
| `*.mp4; *.mkv` | All videos of these kinds |
| `size:>1gb older:1y` | Files over 1 GB that haven't changed for a year |
| `ext:zip,rar` | Archives |
| `type:folder node_modules` | Folders with that name |
| `/^IMG_\d+/` | Names that match a pattern (a *regular expression*) |

</details>

<details>
<summary><b>Use it in scripts, without a window</b></summary>

<br>

This writes a report about a folder, three levels deep:

```powershell
.\DiskCanopy.exe --export report.csv "C:\Users" --depth 3
```

You should see a new `report.csv`. The end of the name decides the kind of report: `.csv`, `.html`, `.xml` or `.txt`. Add `--files` to list single files too.

This saves a whole scan, so you can open it or compare with it later:

```powershell
.\DiskCanopy.exe --save today.dcscan "C:\Users"
```

On Linux the program is `./DiskCanopy`, on a Mac `DiskCanopy.app/Contents/MacOS/DiskCanopy`:

```bash
./DiskCanopy --export report.csv ~/Downloads --depth 3
```

These commands print nothing when they work. The result code says what happened:

| Code | Meaning |
|---|---|
| `0` | It worked |
| `2` | The command was not understood, or no folder was given |
| `3` | The folder could not be scanned |
| `4` | The file could not be written |

</details>

<details>
<summary><b>Build it yourself</b></summary>

<br>

You need [Rust](https://rustup.rs) and, on Windows, the C++ build tools that its installer offers. In the project folder:

```powershell
cargo build --release
```

You should see `Finished`. The program is in `target/release`. This runs all tests:

```powershell
cargo test
```

You should see `test result: ok` for each group. The tests delete only files they made themselves.

</details>

<details>
<summary><b>Something went wrong?</b></summary>

<br>

| What you see | What to do |
|---|---|
| "… folders without access" at the bottom | Your system locks some folders. On a Mac, add DiskCanopy under **System Settings → Privacy & Security → Full Disk Access** if you want them counted |
| The Mac asks if DiskCanopy may see your Desktop or Photos | That is macOS protecting you. Without a yes, those folders stay uncounted |
| The first scan is slow | The system has to read every folder from the disk once. The next scans are much faster |
| "Size" is bigger than the drive | Some files are compressed, are online-only, or have several names. **On disk** is the space really used |
| "… could not be deleted" | The file is in use, or belongs to another account |
| "This is not a valid DiskCanopy scan file." for an old scan | Scans saved with version 1.0 don't open in 2.0. Scan again |
| No window for choosing a folder on Linux | Install `xdg-desktop-portal` for your desktop, or start it with a folder: `./DiskCanopy ~/Downloads` |
| The window closed by itself | Look at `crash.log` in the settings folder (see Part 4) and open an issue |

</details>

---

## 🔬 Part 3 · Deep-dive: how it works

### The big picture

```mermaid
flowchart TD
    A["You pick a drive or folder"] --> B["Many threads list the folders"]
    B --> C["One tree in memory"]
    C --> D["Tree, treemap, charts"]
    C --> E["Search and duplicates"]
    C --> F["Saved scans and exports"]
    D --> G{"Delete something?"}
    G -- "protected place" --> H["Refused"]
    G -- "you said yes" --> I["Recycle Bin or Trash"]
```

<details>
<summary><b>The four steps in words</b></summary>

<br>

**1. Listing folders.** Up to 12 threads (workers running side by side) read the folders. Windows gives the size, dates and ID of many files in one answer, so no file has to be opened. Spinning hard disks get only 4 threads, because more would make the disk jump around.

**2. Counting correctly.** One file can have several names (a *hard link*). DiskCanopy recognises them by their ID and counts their space once. Links and other drives inside a folder are shown but never followed, so nothing is counted twice.

**3. Showing it.** Every file and folder is one small record that never moves, so the window can show the tree **while** the scan is still filling it. Heavy work runs in the background, and an idle window does nothing.

**4. Deleting carefully.** The app checks each item when you press `Del`, shows the full path, and checks everything **again** after you say yes, because files can change in between.

</details>

<details>
<summary><b>More detail: treemap, duplicates, text and saved scans</b></summary>

<br>

**The treemap.** A "squarified" layout keeps the blocks close to squares, which are easier to compare than thin strips. Files too small to see are drawn together as one block, so even a folder with a million files opens quickly.

**Finding duplicates.** Files are grouped by size first, because different sizes can't be equal. Then the start of each file is compared, and only what is left is read completely and compared by a fingerprint (SHA-256, a short code worked out from everything in the file).

**One look everywhere.** The app draws every pixel itself, with the fonts of your system. That is why it looks the same on all three systems, and Arabic, Japanese and emoji names appear correctly. Invisible characters that could make `program.exe` look like a picture are shown as `�`.

**Saved scans.** A `.dcscan` file is compressed and has a checksum, so a damaged file gives a message instead of wrong numbers. A saved scan is only for looking: the app never opens or deletes a file through it, because the file may be old or come from someone else.

**Why Rust?** Rust checks at build time for the memory mistakes that cause many crashes and security holes. The few places that must talk to the system directly are all in one folder, `src/sys`. Everywhere else, the compiler refuses such code.

</details>

<details>
<summary><b>Measured speed, compared with the C++ version</b></summary>

<br>

Measured on one Intel i7-13650HX laptop with an SSD and Windows 11, on a C: drive with 1.37 million files and folders that Windows had read before:

| What | 1.0 (C++) | 2.0 (Rust) |
|---|---|---|
| Scan the whole drive | 3.3 s | 3.6 s |
| Scan `C:\Windows` | 1.02 s | 1.09 s |
| Draw one frame while scrolling | 5 to 13 ms | 5 to 8 ms (donut chart: 16 ms) |

Both versions gave the same sizes for the same folders. Rust is about 10% slower at scanning; the reason for the change was safety and the two new systems. The first scan after starting the computer takes longer, often minutes on a full drive. An older PC or a spinning hard disk is slower too. macOS and Linux speed was not measured.

</details>

<details>
<summary><b>What each file does</b></summary>

<br>

```text
DiskCanopy/
├── src/
│   ├── core/             the engine, no window code
│   │   ├── scan          lists folders with many threads
│   │   ├── store         the tree in memory
│   │   ├── analysis      types, ages, owners, largest files
│   │   ├── search        search words and filters
│   │   ├── dupes         finds equal files
│   │   ├── treemap       block layout and colours
│   │   ├── snapshot      saved scans
│   │   ├── compare       what changed since a saved scan
│   │   ├── history       sizes of earlier scans
│   │   ├── report        CSV, HTML, XML and text
│   │   ├── protect       places that may not be deleted
│   │   └── text          sizes, dates and names
│   ├── sys/              everything that differs per system: windows, macos, linux
│   ├── ui/               the window: app state, views, menus, drawing, input
│   ├── cli.rs            the commands for scripts
│   └── main.rs           the start
├── tests/                engine, window and deleting tests
├── benches/              speed test
├── packaging/            makes the downloads
├── res/                  icon and Windows settings
├── tools/                scripts that draw the icon and collect the licenses
├── assets/               pictures for this page
├── LICENSE               who owns the project and what is allowed
└── THIRD-PARTY-LICENSES.txt   the licenses of the libraries inside
```

</details>

---

## 🔒 Part 4 · Security, Scope & Metadata

### Security

| Question | Answer |
|---|---|
| **What files does it read or change?** | It reads names, sizes and dates. It reads file *contents* only when you search for duplicates. It deletes only after you confirm, and never edits your files. It writes reports and saved scans where you choose |
| **Does it use the internet?** | No. It only reaches a network drive if you scan one |
| **Does it need special permissions?** | No. It runs as your normal account |
| **Does it store personal data or passwords?** | No passwords. It keeps your settings, the total sizes of earlier scans and, after a crash, a `crash.log` in one folder (below). You can turn the history off in **More** |

**Built-in protection:** the app refuses to delete a whole drive, system folders, your account folder, and your Desktop or Documents folder itself. Files *inside* Desktop and Documents can be deleted as usual. If you tick *every* copy of a duplicate, the question warns you.

> [!CAUTION]
> Saved scans and exports contain your file and folder names. Be careful who you share them with.

<details>
<summary><b>Where the settings are, and how to remove everything</b></summary>

<br>

| System | Folder |
|---|---|
| Windows | `%APPDATA%\DiskCanopy` |
| macOS | `~/Library/Application Support/DiskCanopy` |
| Linux | `~/.config/DiskCanopy` |

To remove DiskCanopy, delete the program and this folder. On Windows, first turn off **More → Add "Scan with DiskCanopy" to Explorer** if you used it; it is an entry in your own account's registry (the Windows settings store).

</details>

**Found a bug?** Open an [issue](https://github.com/Itsloai121/DiskCanopy/issues). **Found a security problem?** Tell the author privately through their GitHub profile, not in a public issue.

### Scope

| ✅ It does | ❌ It doesn't |
|---|---|
| Scan local drives, USB drives, folders and network shares | Scan cloud accounts or phones |
| Export CSV, HTML, XML and text | Write Excel or PDF files (CSV opens in Excel, and HTML can be printed to PDF) |
| Find exact duplicates | Find photos that only look similar |
| Keep a history when you scan | Scan by itself on a schedule |

**Known limits:**

- **macOS and Linux were only tested automatically** on GitHub's computers. Nobody has used it by hand on a real Mac or Linux PC yet.
- "Turbo mode" from version 1.0, which read the NTFS file table as administrator, is not in 2.0.
- "Scan with DiskCanopy" in the right-click menu exists only on Windows.
- Very long lists show the first 20,000 rows.

DiskCanopy is an independent project. It was inspired by disk-space tools such as TreeSize, but it shares no code, name or artwork with them and isn't connected to their makers.

### License

Copyright © 2026 Loai (zynx). All rights reserved.

> [!IMPORTANT]
> You may download DiskCanopy and run it for personal use, free of charge. It is **not** an open-source project: without written permission from the author, you may not copy its code, change, share or sell it, or claim it as your own.

The full text is in [LICENSE](LICENSE). The libraries inside have their own open licenses, listed in [THIRD-PARTY-LICENSES.txt](THIRD-PARTY-LICENSES.txt).

### Metadata

| | |
|---|---|
| **Version** | 2.0.0 |
| **Status** | Working |
| **Language** | Rust |
| **Tested on** | Windows 11; Windows, macOS and Ubuntu 22.04 automatically on GitHub |
| **License** | All rights reserved, free for personal use, see [LICENSE](LICENSE) |
| **Author** | Loai (zynx), [@Itsloai121](https://github.com/Itsloai121) |

<details>
<summary><b>Changelog</b></summary>

<br>

| Version | What changed |
|---|---|
| **2.0.0** | Rewritten in Rust. Runs on Windows, macOS and Linux. Saved scans are only for looking. Extra checks before deleting. No turbo mode. Scans saved with 1.0 don't open; settings and history are kept |
| **1.0.0** | First version, for Windows, in C++. Still available under the tag [`v1.0.0`](https://github.com/Itsloai121/DiskCanopy/tree/v1.0.0) |

</details>

---

<div align="center">

**DiskCanopy** · by **Loai (zynx)**

</div>
