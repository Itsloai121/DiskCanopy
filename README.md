<div align="center">

<img src="assets/banner.svg" alt="DiskCanopy: See what fills your disk, in seconds." width="100%">

<br>

![C++20](https://img.shields.io/badge/C%2B%2B-20-3776AB?style=for-the-badge) ![Platform](https://img.shields.io/badge/platform-Windows%2010%20%7C%2011-0F766E?style=for-the-badge) ![Version](https://img.shields.io/badge/version-1.0.0-7C3AED?style=for-the-badge) ![Tests](https://img.shields.io/badge/tests-396%20checks%20pass-15803D?style=for-the-badge) ![License](https://img.shields.io/badge/license-All%20Rights%20Reserved-B45309?style=for-the-badge)

**A small, fast Windows app that shows which folders and files use up your disk, and helps you clean up safely.**

[Introduction](#-part-1--introduction) · [Use it safely](#-part-2--how-to-use-it-and-run-it-safely) · [How it works](#-part-3--deep-dive-how-it-works) · [Security & scope](#-part-4--security-scope--metadata)

</div>

---

## 💡 Part 1 · Introduction

### The problem

Windows tells you that a disk is full, but not **why**. Explorer shows no size next to a folder, and checking the properties of every folder one by one takes forever.

### The idea

DiskCanopy reads the whole drive once, adds up every folder, and shows the result as a sorted tree next to a picture. The biggest things are at the top of the list and are the biggest blocks in the picture, so you find them without searching.

<img src="assets/screenshot-dark.png" alt="DiskCanopy with a folder tree on the left and a coloured treemap on the right" width="100%">

<sub>All pictures here show a made-up example drive.</sub>

**How to read the picture:** this kind of picture is called a *treemap*. Every block is one file. The bigger the block, the more space it takes. Blocks in the same folder sit together, and the colour tells you the kind of file: blue is video, orange is images, pink is archives, and so on.

| What you get | Why it helps |
|---|---|
| **Folder tree** with size, size on disk, percent, files and dates | The biggest folder is always on top |
| **Treemap**: the whole drive as one picture | One huge forgotten file stands out at once |
| **Chart** (donut or bars) and **Contents** table | Compare the folders next to each other |
| **File types**, **Ages** and **Largest** files | Find old videos, big archives and things you never open |
| **Duplicates** | Finds files that are exactly the same, and can tick the extra copies for you while keeping one |
| **Owners** | Shows which user account the space belongs to |
| **Search** with filters such as `size:>1gb older:1y` | Finds exactly the files you mean |
| **History** and **Compare** | Shows what grew since an earlier scan |
| **Export** to CSV, HTML, XML or text | Use the numbers in Excel or share a report |

<details>
<summary><b>More pictures</b></summary>

<br>

**Light theme**

<img src="assets/screenshot-light.png" alt="The same view in the light theme" width="100%">

**Chart**

<img src="assets/screenshot-chart.png" alt="A donut chart of the folders on the example drive" width="100%">

**File types**

<img src="assets/screenshot-types.png" alt="A list of file types with their size, share and number of files" width="100%">

**History**

<img src="assets/screenshot-history.png" alt="A line that shows how the drive grew over a year" width="100%">

</details>

### The goal

> Answer "where did my space go?" in a few seconds, without slowing the computer down and without ever deleting something by surprise.

---

## 🚀 Part 2 · How to use it and run it safely

### What you need

| Requirement | Why |
|---|---|
| Windows 10 or 11, 64-bit | The app uses Windows' own drawing and disk functions |
| Nothing else to *run* it | Everything is inside one `.exe`, with no installer |
| Visual Studio 2022 or its Build Tools, with the C++ workload | Only if you want to *build* it yourself |

### Start it

Double-click **`DiskCanopy.exe`**, then click a drive. The list and the picture fill in while it scans, so you can look around right away.

You can also start it on one folder. Open PowerShell in the project folder and run:

```powershell
.\DiskCanopy.exe "C:\Users"
```

You should see the DiskCanopy window open with `C:\Users` already scanning.

### Your first clean-up

1. **Scan** your drive and look at the top of the list. That's where most of your space is.
2. **Go deeper.** Double-click a folder in the list to open it, or a block in the picture to step into it. `Backspace` goes back up.
3. **Check what you found.** Right-click anything to open it, show it in Explorer or copy its path.
4. **Look at Largest, Ages and Duplicates.** They find the files that are easiest to let go of.
5. **Delete only what you recognise.** Press `Del`, read the question, then confirm.

### Build it yourself

You don't need this if you only want to use the app. This compiles it and puts a fresh `DiskCanopy.exe` in the project folder:

```powershell
powershell -ExecutionPolicy Bypass -File .\build.ps1
```

You should see `Built`, followed by the path of the new `DiskCanopy.exe`.

This builds and runs the tests:

```powershell
powershell -ExecutionPolicy Bypass -File .\build.ps1 -Test
```

You should see this at the end:

```text
ok      text helpers
ok      protected folders
ok      folder scan
ok      disk usage, links, sparse, compressed
ok      types, ages, search, duplicates, owners
ok      treemap
ok      snapshots, reports, history
ok      NTFS file table
396 checks, 0 failed
```

### Useful keys

| Key | What it does | Key | What it does |
|---|---|---|---|
| `Ctrl+O` | Choose a folder | `Ctrl+1` … `Ctrl+0` | Switch views |
| `F5` | Scan again | `Shift+F5` | Scan only the selected folder again |
| `Esc` | Stop scanning | `Ctrl+F` | Search |
| `Backspace` | Up one folder | `Alt+Left` | Back |
| `Del` | Move to the Recycle Bin | `Ctrl+S` | Save the scan |
| `Ctrl+E` | Export | `F1` | All shortcuts |

### Search examples

| Type this | To find |
|---|---|
| `*.mp4; *.mkv` | All videos of these kinds |
| `size:>1gb older:1y` | Files over 1 GB that haven't changed for a year |
| `ext:zip,rar` | Archives |
| `type:folder node_modules` | Folders with that name |
| `/^IMG_\d+/` | Names that match a pattern (a *regular expression*) |

### Use it in scripts

These run without opening a window, so a script can use them.

This writes a report about a folder, three levels deep:

```powershell
.\DiskCanopy.exe --export report.csv "C:\Users" --depth 3
```

You should see a new `report.csv` in the folder you are in. The end of the name decides the kind of report: `.csv`, `.html`, `.xml` or `.txt`. Add `--files` to list single files too.

This saves a whole scan, so you can open it or compare with it later:

```powershell
.\DiskCanopy.exe --save today.dcscan "C:\Users"
```

You should see a new `today.dcscan`. Both commands print nothing, and the file appears when the scan is done.

<details>
<summary><b>Result codes, for scripts that check if it worked</b></summary>

<br>

| Code | Meaning |
|---|---|
| `0` | It worked |
| `2` | No folder was given |
| `3` | The folder could not be scanned |
| `4` | The file could not be written |

</details>

### Run it safely

> [!WARNING]
> Looking is always safe, but **deleting is real**. `Del` moves things to the Recycle Bin after asking you. `Shift+Del` deletes for good and can't be undone. Don't delete a file if you don't know what it is, even when it is large.

- ✅ Scan first, then look at **Largest** and **Duplicates** before you touch anything.
- ✅ Prefer the Recycle Bin. The space becomes free once you empty it, so you still have time to change your mind.
- ✅ Uninstall programs through Windows Settings instead of deleting their folders.

> [!TIP]
> Save a scan today (`Ctrl+S`). Next month, open **More → Compare with a saved scan** to see exactly what grew.

<details>
<summary><b>Something went wrong?</b></summary>

<br>

| What you see | What to do |
|---|---|
| "… folders without access" at the bottom | Windows locks some system folders for normal accounts. Use **More → Restart as administrator** if you want them counted |
| The first scan is slow | Windows has to read every folder from the disk once. The next scans are much faster |
| "Size" is bigger than the drive | Some files are compressed, are online-only, or have several names. **On disk** is the space really used |
| "… could not be deleted" | The file is in use. Close the program that uses it and try again |
| "The C++ workload for Visual Studio 2022 was not found" | Only for building: install the Build Tools with "Desktop development with C++" |

</details>

---

## 🔬 Part 3 · Deep-dive: how it works

### The big picture

Windows drives usually use a system called **NTFS**. It keeps one big table with a line for every file. DiskCanopy can read that table directly (*turbo mode*), or ask Windows folder by folder (*normal mode*). Both give the same kind of result.

```mermaid
flowchart TD
    A["You pick a drive or folder"] --> B{"Whole NTFS drive,<br>run as administrator?"}
    B -- "yes" --> C["Turbo: read the drive's file table"]
    B -- "no" --> D["Normal: many threads list the folders"]
    C -- "table looks wrong" --> D
    C --> E["One tree in memory"]
    D --> E
    E --> F["Tree, treemap, charts and lists"]
    E --> G["Search and duplicates in the background"]
    E --> H["Saved scans, history and exports"]
```

### Step by step

**1. Listing folders.** In normal mode, up to 12 threads (workers running side by side) ask Windows for whole folders at a time, with the size, dates and ID of every file in one answer. That avoids opening each file, which is why it is fast. Spinning hard disks get only 4 threads, because more would make the disk jump around.

**2. Counting correctly.** One file can have several names (a *hard link*). DiskCanopy recognises them by their ID and counts their space once. Links to other folders are shown but never followed, so nothing is counted twice. For compressed and online-only files, **On disk** shows the space they really use.

**3. The tree in memory.** Every file and folder is one small 64-byte record, plus its name. Records never move, so the window can show the tree **while** the scan is still filling it.

**4. Drawing the treemap.** A "squarified" layout keeps the blocks close to squares, which are easier to compare than thin strips. Files too small to see are drawn together as one block, so even a folder with a million files opens quickly.

**5. Finding duplicates.** Files are grouped by size first, because different sizes can't be equal. Only the remaining ones are read and compared by a fingerprint (SHA-256, a short code worked out from everything in the file). Same fingerprint means same file.

**6. Staying smooth.** All heavy work runs in the background. The window only draws what you can see, using the graphics card, and does nothing at all while you aren't using it.

### Measured speed

Measured on an Intel i7-13650HX laptop with an SSD, scanning a C: drive with 2.4 million files and 195,000 folders:

| What | Result |
|---|---|
| Scan again, when Windows remembers the folders | about 3 to 9 seconds |
| The very first scan, with nothing remembered | about 3 and a half minutes |
| Drawing one frame while scrolling | about 5 to 13 ms |
| Memory with the whole drive loaded | about 330 to 400 MB |
| Processor use while idle | 0 ms in 10 seconds |

### Project structure

```text
DiskCanopy/
├── DiskCanopy.exe        the finished app
├── build.ps1             builds the app; -Test runs the tests, -Bench builds the speed test
├── src/
│   ├── core/             the engine, no window code
│   │   ├── scanner       lists folders with many threads
│   │   ├── mft           turbo mode: reads the NTFS file table
│   │   ├── store         the tree in memory
│   │   ├── analysis      types, ages, owners, search, duplicates
│   │   ├── treemap       block layout and colours
│   │   ├── files         exports, saved scans, history, protected folders
│   │   └── common        text, dates and small helpers
│   └── ui/               the window
│       ├── main          start-up and command line
│       ├── window        mouse, keyboard, scans, settings
│       ├── model         rows and lists that are shown
│       ├── paint         draws every view
│       ├── actions       menus, deleting, exporting
│       ├── gfx           drawing helpers
│       └── uitest        drives the window invisibly for tests
├── tests/                engine tests and a speed test
├── res/                  icon, version, Windows settings
├── tools/                build helper, and the script that draws the icon
├── assets/               pictures for this page
└── LICENSE               who owns the project and what is allowed
```

---

## 🔒 Part 4 · Security, Scope & Metadata

### Security

| Question | Answer |
|---|---|
| **What files does it read or change?** | It reads names, sizes and dates. It reads file *contents* only when you search for duplicates. It deletes files only after you confirm, and never edits them. It writes reports and saved scans where you choose |
| **Does it use the internet?** | No. It contains no network code. It only reaches a network drive if you scan one |
| **Does it need special permissions?** | No. Administrator rights are optional, for turbo mode and system folders |
| **Does it store personal data or passwords?** | It saves your settings and the total sizes of earlier scans in `%APPDATA%\DiskCanopy`. You can turn the history off in **More**. If you switch on the Explorer menu entry, it adds that entry to your own account's registry (the Windows settings store). Saved scans and exports contain file names, so be careful who you share them with |

**Built-in protection:** the app refuses to delete a whole drive, Program Files, your account folder, your Desktop or Documents folder, and any folder that contains one of them. Everything inside the Windows folder is protected too, except its `Temp` files. Files *inside* your Desktop or Documents can be deleted as usual. If you tick *every* copy of a duplicate, the question warns you.

**Remove it completely:** turn off **Add "Scan with DiskCanopy" to Explorer** in **More** if you used it, then delete this folder and `%APPDATA%\DiskCanopy`.

**Found a security problem?** Tell the author privately through their GitHub profile, not in a public issue.

### Scope

| ✅ It does | ❌ It doesn't |
|---|---|
| Scan local drives, USB drives, folders and network shares | Scan cloud accounts, phones or servers directly |
| Export CSV, HTML, XML and text | Write Excel or PDF files (CSV opens in Excel, and HTML can be printed to PDF) |
| Find exact duplicates | Find photos that only look similar |
| Keep a history when you scan | Scan by itself on a schedule or send e-mail reports |

**Known limits:**

- Turbo mode is tested only with made-up file tables, not yet on a real drive. If the table looks wrong, the app goes back to the normal scan.
- The speeds above come from one laptop. An older PC or a spinning hard disk will be slower.
- Very long lists show the first 20,000 rows.
- The app isn't signed, so Windows may show a warning if you download it on another PC.

DiskCanopy is an independent project. It was inspired by disk-space tools such as TreeSize, but it shares no code, name or artwork with them and isn't connected to their makers.

### License

Copyright © 2026 Loai (zynx). All rights reserved.

> [!IMPORTANT]
> This is **not** an open-source project. Without written permission from the author, you may not copy, change, share or sell it, claim it as your own, or remove the copyright notice. Only exceptions that the law itself gives you still apply.

The full text is in [LICENSE](LICENSE). To ask for permission, contact the author through their GitHub profile.

### Metadata

| | |
|---|---|
| **Name** | DiskCanopy |
| **Version** | 1.0.0 |
| **Status** | Working |
| **Language** | C++20, Win32 and Direct2D, no outside libraries |
| **Tested on** | Windows 11 |
| **License** | All Rights Reserved, see [LICENSE](LICENSE) |
| **Author** | Loai (zynx), [@Itsloai121](https://github.com/Itsloai121) |

---

<div align="center">

**DiskCanopy** · by **Loai (zynx)**

</div>
