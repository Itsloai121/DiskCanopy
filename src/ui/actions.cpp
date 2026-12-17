// Commands: menus, opening and deleting files, export, saved scans.
#include "app.h"

#include <commctrl.h>
#include <shellapi.h>
#include <shlobj.h>
#include <shobjidl.h>

namespace ui {

enum Menu : int { mNone = 0, mFirstShell = 0x6000, mLastShell = 0x7FFF };

static void add(HMENU m, int id, const std::wstring& text, bool checked = false, bool enabled = true) {
    AppendMenuW(m, MF_STRING | (checked ? MF_CHECKED : 0) | (enabled ? 0 : MF_GRAYED), static_cast<UINT_PTR>(id), text.c_str());
}
static void gap(HMENU m) { AppendMenuW(m, MF_SEPARATOR, 0, nullptr); }

int App::popup(HMENU menu, POINT p) {
    int r = 0;
#ifdef DC_UITEST
    (void)p;
#else
    r = TrackPopupMenuEx(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, p.x, p.y, hwnd_, nullptr);
#endif
    DestroyMenu(menu);
    hover_ = {};
    redraw();
    return r;
}

void App::command(int id, int arg, POINT p) {
    Entry* e = current();
    switch (id) {
        case idScan: return scanMenu(p);
        case idStopRefresh:
            if (!e) return;
            if (e->scan->running()) e->scan->cancel();
            else refreshItem({e->id, 0});
            return redraw();
        case idMetric:
            set_.metric = static_cast<Metric>(arg);
            if (treeSort_ == tcSize || treeSort_ == tcAlloc || treeSort_ == tcFiles || treeSort_ == tcPercent) {
                treeSort_ = arg == 0 ? tcSize : arg == 1 ? tcAlloc : tcFiles;
                treeDesc_ = true;
            }
            rebuildTree();
            mapStale_ = true;
            rebuildLines();
            return redraw();
        case idUnit: {
            HMENU m = CreatePopupMenu();
            static const wchar_t* names[] = {L"Automatic", L"Bytes", L"KB", L"MB", L"GB", L"TB"};
            for (int i = 0; i < 6; ++i) add(m, i + 1, names[i], static_cast<int>(set_.unit) == i);
            if (const int r = popup(m, p)) set_.unit = static_cast<Unit>(r - 1);
            return redraw();
        }
        case idExpand: {
            HMENU m = CreatePopupMenu();
            add(m, 1, L"Close everything");
            for (int i = 1; i <= 5; ++i) add(m, i + 1, i == 1 ? L"Open 1 level" : L"Open " + std::to_wstring(i) + L" levels");
            gap(m);
            add(m, 99, L"Open every folder");
            const int r = popup(m, p);
            if (r) expandTo(r == 99 ? 1000 : r - 1);
            return;
        }
        case idExport: return exportMenu(p);
        case idTurbo: return restartElevated();
        case idTheme:
            set_.theme = t_->dark ? 1 : 2;
            applyTheme();
            return;
        case idMore: return moreMenu(p);
        case idSearch: SetFocus(edit_); return;
        case idClearSearch: SetWindowTextW(edit_, L""); return;
        case idUp: onKey(VK_BACK); return;
        case idCrumb: return select({sel_.scan, static_cast<u32>(arg)});
        case idTab: return setView(static_cast<View>(arg));
        case idTreeHead:
            if (treeSort_ == arg) treeDesc_ = !treeDesc_;
            else {
                treeSort_ = arg;
                treeDesc_ = arg != tcName;
            }
            rebuildTree();
            return redraw();
        case idTableHead: {
            const int v = static_cast<int>(view_);
            if (sort_[v] == arg) desc_[v] = !desc_[v];
            else {
                sort_[v] = arg;
                const auto cols = columns();
                desc_[v] = arg < static_cast<int>(cols.size()) && cols[arg].right;
            }
            rebuildLines();
            return redraw();
        }
        case idDrive:
        case idCard:
            if (arg < static_cast<int>(drives_.size())) startScan(drives_[arg].root);
            return;
        case idPick: return pickFolder();
        case idOpenSaved: {
            const std::wstring f = fileDialog(false, L"Open a saved scan", {{L"DiskCanopy scan", L"*.dcscan"}}, L"");
            if (!f.empty()) openSaved(f);
            return;
        }
        case idChartMode: set_.donut = arg == 0; return redraw();
        case idOwnersStart: return startOwners();
        case idDupStart: return startDuplicates();
        case idDupMin: {
            static const u64 sizes[] = {1, 10 << 10, 100 << 10, 1 << 20, 10 << 20, 100 << 20, 1 << 30};
            HMENU m = CreatePopupMenu();
            for (int i = 0; i < 7; ++i) add(m, i + 1, i ? formatSize(sizes[i]) : L"Any size", set_.dupMin == sizes[i]);
            if (const int r = popup(m, p)) set_.dupMin = sizes[r - 1];
            return redraw();
        }
        case idDupSelect: {
            HMENU m = CreatePopupMenu();
            add(m, 1, L"Extra copies, keep the newest of each");
            add(m, 2, L"Extra copies, keep the oldest of each");
            add(m, 3, L"Nothing");
            if (const int r = popup(m, p)) pickDuplicates(r - 1);
            return;
        }
        case idDeletePicked: return removeItems(pickedNodes(), sel_.scan, false);
        case idStopCompare:
            compare_.reset();
            compareScan_ = -1;
            if (treeSort_ == tcChange) treeSort_ = tcSize;
            rebuildTree();
            rebuildLines();
            return redraw();
        case idToastClose: toast_.clear(); return redraw();
        default: return;
    }
}

// ---- Menus -------------------------------------------------------------------------------------

void App::scanMenu(POINT p) {
    HMENU m = CreatePopupMenu();
    for (size_t i = 0; i < drives_.size(); ++i) {
        const VolumeInfo& v = drives_[i];
        add(m, 100 + static_cast<int>(i), v.root.substr(0, 2) + L"  " + (v.label.empty() ? L"Local disk" : v.label) + L"\t" + formatSize(v.total - v.free) + L" used");
    }
    gap(m);
    add(m, 1, L"Choose folder…\tCtrl+O");
    add(m, 2, L"Open a saved scan…");
    const int r = popup(m, p);
    if (r == 1) pickFolder();
    else if (r == 2) command(idOpenSaved, 0, p);
    else if (r >= 100 && r - 100 < static_cast<int>(drives_.size())) startScan(drives_[r - 100].root);
}

void App::moreMenu(POINT p) {
    Entry* e = current();
    const bool done = e && !e->scan->running();
    HMENU m = CreatePopupMenu();
    add(m, 1, L"Save this scan…\tCtrl+S", false, done);
    add(m, 2, L"Compare with a saved scan…", false, done);
    add(m, 3, L"Remove this scan from the list", false, e != nullptr);
    gap(m);
    add(m, 4, L"Folders and files to skip…", !set_.excludes.empty());
    add(m, 5, L"Remember sizes for the History view", set_.keepHistory);
    add(m, 6, L"Add “Scan with DiskCanopy” to Explorer", explorerMenuInstalled());
    gap(m);
    add(m, 7, L"Use the Windows theme", set_.theme == 0);
    add(m, 8, L"Restart as administrator (turbo scan)", false, !elevated_);
    gap(m);
    add(m, 9, L"About and shortcuts\tF1");
    switch (popup(m, p)) {
        case 1: return saveScan();
        case 2: return compareWith();
        case 3: return closeScan(e->id);
        case 4: return editExcludes();
        case 5: set_.keepHistory = !set_.keepHistory; return;
        case 6: return setExplorerMenu(!explorerMenuInstalled());
        case 7:
            set_.theme = set_.theme == 0 ? (t_->dark ? 2 : 1) : 0;
            return applyTheme();
        case 8: return restartElevated();
        case 9: return about();
        default: return;
    }
}

void App::exportMenu(POINT p) {
    HMENU m = CreatePopupMenu();
    const bool table = view_ != View::Map && view_ != View::Chart;
    add(m, 1, L"Folders below the selected one…\tCtrl+E");
    add(m, 2, L"Folders and files…");
    add(m, 3, L"The list on the right…", false, table);
    add(m, 4, L"Copy the list on the right", false, table);
    switch (popup(m, p)) {
        case 1: return exportFolders(false);
        case 2: return exportFolders(true);
        case 3: return exportView();
        case 4:
            copyText(tableToText(tableData()));
            return toast(L"List copied");
        default: return;
    }
}

void App::itemMenu(std::vector<u32> nodes, int scanId, POINT p) {
    Entry* e = entry(scanId);
    if (!e || nodes.empty()) return;
    const Store& s = e->scan->store();
    const bool one = nodes.size() == 1, dir = s.isDir(nodes[0]), root = nodes[0] == 0, busy = e->scan->running();
    const std::wstring path = s.path(nodes[0]);
    HMENU m = CreatePopupMenu();
    if (one) {
        add(m, 1, dir ? L"Open in Explorer" : L"Open");
        if (!root) add(m, 2, L"Show in Explorer");
        if (dir) add(m, 3, L"Open a terminal here");
        if (dir && !root) add(m, 4, L"Look inside");
        if (!dir || s.node(nodes[0]).parent != folderOf(sel_)) add(m, 5, L"Show in the tree");
        gap(m);
        if (dir) add(m, 6, root ? L"Scan again\tF5" : L"Scan this folder again", false, !busy && !(e->saved && !root));
    }
    add(m, 7, one ? L"Copy path\tCtrl+C" : L"Copy paths\tCtrl+C");
    if (one && !root) add(m, 8, L"Skip this from now on");
    gap(m);
    add(m, 9, L"Move to the Recycle Bin…\tDel", false, !root && !busy);
    if (root) add(m, 10, L"Remove this scan from the list");
    if (one) {
        gap(m);
        add(m, 11, L"Windows menu…");
        add(m, 12, L"Properties\tAlt+Enter");
    }
    switch (popup(m, p)) {
        case 1: return openPath(path);
        case 2: return reveal(path);
        case 3: {
            const std::wstring args = L"-d \"" + path + (path.back() == L'\\' ? L"\\" : L"") + L"\"";
            if (reinterpret_cast<INT_PTR>(ShellExecuteW(hwnd_, nullptr, L"wt.exe", args.c_str(), nullptr, SW_SHOWNORMAL)) <= 32)
                ShellExecuteW(hwnd_, nullptr, L"powershell.exe", nullptr, path.c_str(), SW_SHOWNORMAL);
            return;
        }
        case 4:
        case 5: return select({scanId, nodes[0]});
        case 6: return refreshItem({scanId, nodes[0]});
        case 7: {
            std::wstring t;
            for (u32 n : nodes) t += (t.empty() ? L"" : L"\r\n") + s.path(n);
            copyText(t);
            return toast(one ? L"Path copied" : L"Paths copied");
        }
        case 8:
            set_.excludes += (set_.excludes.empty() ? L"" : L"; ") + path;
            return toast(L"New scans will skip " + std::wstring(s.name(nodes[0])) + L". You can undo this in the More menu.");
        case 9: return removeItems(std::move(nodes), scanId, false);
        case 10: return closeScan(scanId);
        case 11: return shellMenu(path, p);
        case 12: return properties(path);
        default: return;
    }
}

void App::shellMenu(const std::wstring& path, POINT p) {
    PIDLIST_ABSOLUTE id = nullptr;
    if (FAILED(SHParseDisplayName(path.c_str(), nullptr, &id, 0, nullptr))) return toast(L"Windows cannot find " + path, true);
    ComPtr<IShellFolder> folder;
    PCUITEMID_CHILD child = nullptr;
    ComPtr<IContextMenu> cm;
    if (SUCCEEDED(SHBindToParent(id, IID_PPV_ARGS(&folder), &child)) &&
        SUCCEEDED(folder->GetUIObjectOf(hwnd_, 1, &child, IID_IContextMenu, nullptr, reinterpret_cast<void**>(cm.GetAddressOf())))) {
        HMENU m = CreatePopupMenu();
        if (SUCCEEDED(cm->QueryContextMenu(m, 0, mFirstShell, mLastShell, CMF_NORMAL))) {
            cm.As(&shellMenu2_);
            const int r = popup(m, p);
            shellMenu2_.Reset();
            if (r >= mFirstShell) {
                CMINVOKECOMMANDINFOEX c{sizeof c};
                c.fMask = CMIC_MASK_UNICODE | CMIC_MASK_PTINVOKE;
                c.hwnd = hwnd_;
                c.lpVerb = MAKEINTRESOURCEA(r - mFirstShell);
                c.lpVerbW = MAKEINTRESOURCEW(r - mFirstShell);
                c.nShow = SW_SHOWNORMAL;
                c.ptInvoke = p;
                cm->InvokeCommand(reinterpret_cast<CMINVOKECOMMANDINFO*>(&c));
                // The command may have deleted or renamed it.
                for (auto& e : scans_) {
                    Store& s = e.scan->store();
                    const u32 n = s.findPath(path);
                    if (n != kNone && n != 0 && !e.scan->running() && GetFileAttributesW(longPath(path).c_str()) == INVALID_FILE_ATTRIBUTES) {
                        const u32 parent = s.node(n).parent;
                        s.removeNode(n);
                        if (sel_.scan == e.id && s.removed(sel_.node)) select({e.id, parent});
                        rebuildTree();
                        refreshView(true);
                    }
                }
            }
        } else {
            DestroyMenu(m);
        }
    }
    CoTaskMemFree(id);
}

// ---- Files -------------------------------------------------------------------------------------

void App::openPath(const std::wstring& path) {
#ifndef DC_UITEST
    if (reinterpret_cast<INT_PTR>(ShellExecuteW(hwnd_, nullptr, path.c_str(), nullptr, nullptr, SW_SHOWNORMAL)) <= 32)
        toast(L"Windows could not open " + path, true);
#else
    (void)path;
#endif
}

void App::reveal(const std::wstring& path) {
    PIDLIST_ABSOLUTE id = nullptr;
    if (FAILED(SHParseDisplayName(path.c_str(), nullptr, &id, 0, nullptr))) return toast(L"Windows cannot find " + path, true);
    SHOpenFolderAndSelectItems(id, 0, nullptr, 0);
    CoTaskMemFree(id);
}

void App::properties(const std::wstring& path) { SHObjectProperties(hwnd_, SHOP_FILEPATH, path.c_str(), nullptr); }

void App::copyText(const std::wstring& text) {
    if (!OpenClipboard(hwnd_)) return;
    EmptyClipboard();
    if (HGLOBAL h = GlobalAlloc(GMEM_MOVEABLE, (text.size() + 1) * sizeof(wchar_t))) {
        memcpy(GlobalLock(h), text.c_str(), (text.size() + 1) * sizeof(wchar_t));
        GlobalUnlock(h);
        if (!SetClipboardData(CF_UNICODETEXT, h)) GlobalFree(h);
    }
    CloseClipboard();
}

static std::wstring folderPath(REFKNOWNFOLDERID id) {
    PWSTR p = nullptr;
    std::wstring r;
    if (SUCCEEDED(SHGetKnownFolderPath(id, 0, nullptr, &p))) r = p;
    CoTaskMemFree(p);
    return r;
}

// Folders Windows or the account cannot live without. They can still be looked at, just not deleted from here.
static bool isProtected(const std::wstring& path) {
    static const std::vector<std::wstring> whole = {
        folderPath(FOLDERID_Windows),       folderPath(FOLDERID_ProgramFiles), folderPath(FOLDERID_ProgramFilesX86), folderPath(FOLDERID_ProgramData),
        folderPath(FOLDERID_UserProfiles),  folderPath(FOLDERID_Profile),      folderPath(FOLDERID_RoamingAppData),  folderPath(FOLDERID_LocalAppData),
        folderPath(FOLDERID_Desktop),       folderPath(FOLDERID_Documents)};
    return protectedPath(path, whole, whole[0]);
}

void App::removeItems(std::vector<u32> nodes, int scanId, bool permanent) {
    Entry* e = entry(scanId);
    if (!e || nodes.empty()) return;
    if (e->scan->running()) return toast(L"Wait for the scan to finish before deleting.", true);
    const auto scan = e->scan;
    Store& s = scan->store();
    // Drop items that sit inside another chosen folder.
    const std::set<u32> all(nodes.begin(), nodes.end());
    std::erase_if(nodes, [&](u32 n) {
        if (s.removed(n)) return true;
        for (u32 p = s.node(n).parent; p != kNone; p = s.node(p).parent)
            if (all.count(p)) return true;
        return false;
    });
    if (nodes.empty()) return;
    std::vector<std::wstring> paths;
    u64 bytes = 0;
    for (u32 n : nodes) {
        paths.push_back(s.path(n));
        if (isProtected(paths.back())) return toast(paths.back() + L" belongs to Windows or your account and cannot be deleted here.", true);
        bytes += s.alloc(n);
    }
    const std::wstring what = nodes.size() == 1 ? L"“" + std::wstring(s.name(nodes[0])) + L"”" : formatCount(nodes.size()) + L" items";
    const std::wstring title = permanent ? L"Delete " + what + L" for good?" : L"Move " + what + L" to the Recycle Bin?";
    std::wstring body = formatSize(bytes) + L" on disk";
    if (nodes.size() == 1) body += L"\n" + paths[0];
    if (view_ == View::Dupes) {
        size_t lost = 0;  // groups where every copy is ticked
        for (size_t i = 0; i < lines_.size();) {
            size_t end = i + 1;
            bool every = true;
            for (; end < lines_.size() && !lines_[end].header; ++end) every &= all.count(lines_[end].node) > 0;
            if (lines_[i].header && every && end > i + 1) ++lost;
            i = end;
        }
        if (lost) body += L"\n\nCareful: for " + formatCount(lost) + (lost == 1 ? L" file" : L" files") + L" you ticked every copy, so none will be left.";
    }
    body += permanent ? L"\n\nThis cannot be undone." : L"\n\nThe space becomes free once you empty the Recycle Bin.";
#ifdef DC_UITEST  // no dialogs in scripted runs, and only the folder the script names may lose files
    lastQuestion_ = title + L" | " + body;
    if (deleteOnlyIn_.empty()) return;
    for (const auto& p : paths)
        if (p.rfind(deleteOnlyIn_, 0) != 0) return;
#else
    const TASKDIALOG_BUTTON buttons[] = {{IDYES, permanent ? L"Delete for good" : L"Move to Recycle Bin"}, {IDCANCEL, L"Cancel"}};
    TASKDIALOGCONFIG c{sizeof c};
    c.hwndParent = hwnd_;
    c.dwFlags = TDF_ALLOW_DIALOG_CANCELLATION | TDF_POSITION_RELATIVE_TO_WINDOW | TDF_SIZE_TO_CONTENT;
    c.pszWindowTitle = L"DiskCanopy";
    c.pszMainIcon = permanent ? TD_WARNING_ICON : nullptr;
    c.pszMainInstruction = title.c_str();
    c.pszContent = body.c_str();
    c.cButtons = 2;
    c.pButtons = buttons;
    c.nDefaultButton = permanent ? IDCANCEL : IDYES;
    int pressed = 0;
    if (FAILED(TaskDialogIndirect(&c, &pressed, nullptr, nullptr)) || pressed != IDYES) return;
#endif

    ComPtr<IFileOperation> op;
    if (FAILED(CoCreateInstance(CLSID_FileOperation, nullptr, CLSCTX_ALL, IID_PPV_ARGS(&op)))) return;
    // Windows still warns by itself when something is too big for the Recycle Bin.
    op->SetOperationFlags(FOF_NOCONFIRMATION | (permanent ? 0 : FOF_ALLOWUNDO | FOF_WANTNUKEWARNING));
    op->SetOwnerWindow(hwnd_);
    for (const auto& p : paths) {
        ComPtr<IShellItem> item;
        if (SUCCEEDED(SHCreateItemFromParsingName(p.c_str(), nullptr, IID_PPV_ARGS(&item)))) op->DeleteItem(item.Get(), nullptr);
    }
    op->PerformOperations();

    size_t gone = 0;
    for (size_t i = 0; i < nodes.size(); ++i)
        if (GetFileAttributesW(longPath(paths[i]).c_str()) == INVALID_FILE_ATTRIBUTES) {
            s.removeNode(nodes[i]);
            ++gone;
        }
    if (sel_.scan == scanId) {
        u32 n = sel_.node;
        // Climb out of a deleted branch.
        for (u32 p = n; p != kNone; p = s.node(p).parent)
            if (s.removed(p)) n = s.node(p).parent;
        if (n != sel_.node) select({scanId, n}, true, false);
    }
    picked_.clear();
    mapPick_ = kNone;
    rebuildTree();
    refreshView(true);
    drives_ = listVolumes();
    if (gone == nodes.size()) toast((permanent ? L"Deleted " : L"Moved to the Recycle Bin: ") + what);
    else toast(formatCount(nodes.size() - gone) + L" of " + formatCount(nodes.size()) + L" could not be deleted. They may be in use.", true);
}

// ---- Scans -------------------------------------------------------------------------------------

void App::refreshItem(Ref r) {
    Entry* e = entry(r.scan);
    if (!e || e->scan->running()) return;
    if (e->saved) {
        if (r.node == 0) startScan(std::wstring(e->scan->root()));
        return;
    }
    const Store& s = e->scan->store();
    if (!s.isDir(r.node)) r.node = s.node(r.node).parent;
    // Node numbers below this folder change, so remember what was open by path.
    std::vector<std::wstring> keep;
    for (const TreeRow& row : rows_) {
        if (row.ref.scan != e->id || !row.open || row.group) continue;
        keep.push_back(s.path(row.ref.node));
    }
    reopen_[e->id] = std::move(keep);
    if (sel_.scan == e->id) {
        reselect_[e->id] = s.path(sel_.node);
        sel_ = r;
    }
    back_.clear();
    results_.clear();
    searchIn_ = {};
    owners_.clear();
    ownersOf_ = {};
    dupes_.clear();
    dupesOf_ = {};
    breakdown_ = {};
    breakdownScan_ = -1;
    map_.reset();
    mapPick_ = kNone;
    lines_.clear();
    picked_.clear();
    focusLine_ = -1;
    for (int k : {jobBreakdown, jobMap, jobSearch, jobOwners, jobDupes}) cancelJob(k);
    breakdownBusy_ = mapBusy_ = searchBusy_ = ownersBusy_ = dupesBusy_ = false;
    lastLive_ = GetTickCount64() - 1000;
    if (r.node == 0) {
        // A fresh object also gives back the memory of the old one.
        ScanOptions o;
        o.excludes = splitList(set_.excludes);
        auto fresh = std::make_shared<Scan>(e->scan->root(), o);
        fresh->onDone = [h = hwnd_, id = e->id] { PostMessageW(h, WM_APP_SCANDONE, static_cast<WPARAM>(id), 0); };
        e->scan = fresh;
        std::erase_if(open_, [&](u64 k) { return static_cast<int>(k >> 34) == e->id; });
        open_.insert(static_cast<u64>(e->id) << 34);
        if (compareScan_ == e->id) compare_ = std::make_shared<Comparison>(fresh, std::shared_ptr<const Scan>(compare_, &compare_->before()));
        fresh->start();
    } else {
        e->scan->refresh(r.node);
    }
    SetTimer(hwnd_, 1, 150, nullptr);
    rebuildTree();
    redraw();
}

void App::closeScan(int id) {
    Entry* e = entry(id);
    if (!e) return;
    e->scan->cancel();
    for (int k : {jobBreakdown, jobMap, jobSearch, jobOwners, jobDupes}) cancelJob(k);
    breakdownBusy_ = mapBusy_ = searchBusy_ = ownersBusy_ = dupesBusy_ = false;
    // Let go of the memory on another thread; a big tree takes a moment to free.
    std::thread([s = std::move(e->scan)]() mutable { s.reset(); }).detach();
    std::erase_if(scans_, [&](const Entry& x) { return x.id == id; });
    std::erase_if(open_, [&](u64 k) { return static_cast<int>(k >> 34) == id; });
    std::erase_if(back_, [&](const Ref& r) { return r.scan == id; });
    if (compareScan_ == id) {
        compare_.reset();
        compareScan_ = -1;
    }
    if (sel_.scan == id) {
        sel_ = {};
        map_.reset();
        lines_.clear();
        picked_.clear();
        breakdownScan_ = -1;
    }
    rebuildTree();
    if (!sel_ && !scans_.empty()) select({scans_[0].id, 0}, false, false);
    redraw();
}

void App::pickFolder() {
    const std::wstring f = fileDialog(false, L"Choose a folder to scan", {}, L"", true);
    if (!f.empty()) startScan(f);
}

std::wstring App::fileDialog(bool save, const wchar_t* title, const std::vector<std::pair<const wchar_t*, const wchar_t*>>& types, const std::wstring& name, bool folder) {
#ifdef DC_UITEST
    (void)save, (void)title, (void)types, (void)name, (void)folder;
    return L"";
#else
    ComPtr<IFileDialog> d;
    if (FAILED(CoCreateInstance(save ? CLSID_FileSaveDialog : CLSID_FileOpenDialog, nullptr, CLSCTX_ALL, IID_PPV_ARGS(&d)))) return L"";
    DWORD o = 0;
    d->GetOptions(&o);
    d->SetOptions(o | FOS_FORCEFILESYSTEM | (folder ? FOS_PICKFOLDERS : 0));
    d->SetTitle(title);
    std::vector<COMDLG_FILTERSPEC> specs;
    for (auto& [n, p] : types) specs.push_back({n, p});
    if (!specs.empty()) {
        d->SetFileTypes(static_cast<UINT>(specs.size()), specs.data());
        d->SetDefaultExtension(specs[0].pszSpec + 2);
    }
    if (!name.empty()) d->SetFileName(name.c_str());
    ComPtr<IShellItem> item;
    if (FAILED(d->Show(hwnd_)) || FAILED(d->GetResult(&item))) return L"";
    PWSTR p = nullptr;
    std::wstring r;
    if (SUCCEEDED(item->GetDisplayName(SIGDN_FILESYSPATH, &p))) r = p;
    CoTaskMemFree(p);
    return r;
#endif
}

static std::wstring safeName(std::wstring s) {
    for (auto& c : s)
        if (wcschr(L"\\/:*?\"<>|", c)) c = L'_';
    while (!s.empty() && s.back() == L'_') s.pop_back();
    return s.empty() ? L"scan" : s;
}

void App::saveScan() {
    Entry* e = current();
    if (!e || e->scan->running()) return;
    const std::wstring name = safeName(e->scan->root()) + L" " + formatDate(e->scan->finishedAt, false) + L".dcscan";
    const std::wstring f = fileDialog(true, L"Save this scan", {{L"DiskCanopy scan", L"*.dcscan"}}, name);
    if (f.empty()) return;
    toast(L"Saving…");
    launch(jobFile, [this, scan = e->scan, f](const Cancel&) -> std::function<void()> {
        auto err = std::make_shared<std::wstring>();
        const bool ok = saveSnapshot(*scan, f, *err);
        return [this, ok, err] { toast(ok ? L"Scan saved. Compare it with a later scan to see what grew." : *err, !ok); };
    });
}

void App::compareWith() {
    Entry* e = current();
    if (!e || e->scan->running()) return;
    const std::wstring f = fileDialog(false, L"Compare with a saved scan", {{L"DiskCanopy scan", L"*.dcscan"}}, L"");
    if (f.empty()) return;
    toast(L"Comparing…");
    launch(jobFile, [this, scan = e->scan, id = e->id, f](const Cancel&) -> std::function<void()> {
        auto err = std::make_shared<std::wstring>();
        std::shared_ptr<Scan> old = loadSnapshot(f, *err);
        if (old && !equalsNoCase(old->root(), scan->root())) {
            *err = L"That scan is of " + old->root() + L", not of " + scan->root() + L".";
            old.reset();
        }
        return [this, scan, old, err, id] {
            if (!old) return toast(*err, true);
            toast_.clear();
            compare_ = std::make_shared<Comparison>(scan, old);
            compareScan_ = id;
            treeSort_ = tcChange;
            treeDesc_ = true;
            rebuildTree();
            rebuildLines();
            redraw();
        };
    });
}

static const std::vector<std::pair<const wchar_t*, const wchar_t*>> kReports = {{L"Spreadsheet (CSV)", L"*.csv"}, {L"Web page (HTML), also for printing or PDF", L"*.html"}, {L"Text", L"*.txt"}, {L"XML", L"*.xml"}};

void App::exportFolders(bool files) {
    Entry* e = current();
    if (!e || e->scan->running()) return toast(L"Wait for the scan to finish before exporting.", true);
    const u32 dir = folderOf(sel_);
    const std::wstring f = fileDialog(true, L"Export", kReports, safeName(std::wstring(e->scan->store().name(dir))) + L" report");
    if (f.empty()) return;
    ReportOptions o;
    o.format = reportFormatFor(f);
    o.files = files;
    o.unit = set_.unit;
    if (o.format == ReportFormat::Html) o.maxDepth = files ? 3 : 4;  // a web page with a million rows helps nobody
    toast(L"Exporting…");
    launch(jobFile, [this, scan = e->scan, dir, o, f](const Cancel&) -> std::function<void()> {
        auto err = std::make_shared<std::wstring>();
        const bool ok = exportTree(*scan, dir, o, f, *err);
        return [this, ok, err, f] { toast(ok ? L"Exported to " + f : *err, !ok); };
    });
}

void App::exportView() {
    const std::wstring f = fileDialog(true, L"Export this list", kReports, L"DiskCanopy list");
    if (f.empty()) return;
    std::wstring err;
    const bool ok = exportTable(tableData(), reportFormatFor(f), f, err);
    toast(ok ? L"Exported to " + f : err, !ok);
}

void App::restartElevated() {
#ifndef DC_UITEST
    wchar_t exe[MAX_PATH * 2];
    GetModuleFileNameW(nullptr, exe, MAX_PATH * 2);
    Entry* e = current();
    std::wstring root = e && !e->saved ? e->scan->root() : L"";
    if (!root.empty() && root.back() == L'\\') root += L'\\';  // a lone backslash would escape the quote
    const std::wstring args = root.empty() ? L"" : L"\"" + root + L"\"";
    saveSettings();
    if (reinterpret_cast<INT_PTR>(ShellExecuteW(hwnd_, L"runas", exe, args.c_str(), nullptr, SW_SHOWNORMAL)) > 32) DestroyWindow(hwnd_);
#endif
}

// ---- Small dialogs -----------------------------------------------------------------------------

static std::wstring* g_dialogText = nullptr;

static INT_PTR CALLBACK excludeProc(HWND d, UINT m, WPARAM w, LPARAM) {
    if (m == WM_INITDIALOG) {
        std::wstring t;
        for (auto& p : splitList(*g_dialogText)) t += p + L"\r\n";
        SetDlgItemTextW(d, 10, t.c_str());
        return TRUE;
    }
    if (m == WM_COMMAND && LOWORD(w) == IDOK) {
        const HWND e = GetDlgItem(d, 10);
        std::wstring t(static_cast<size_t>(GetWindowTextLengthW(e)), L'\0');
        GetWindowTextW(e, t.data(), static_cast<int>(t.size()) + 1);
        g_dialogText->clear();
        for (auto& p : splitList(t, L'\n')) *g_dialogText += (g_dialogText->empty() ? L"" : L"; ") + p;
        EndDialog(d, IDOK);
        return TRUE;
    }
    if (m == WM_COMMAND && LOWORD(w) == IDCANCEL) EndDialog(d, IDCANCEL);
    return FALSE;
}

void App::editExcludes() {
    std::wstring t = set_.excludes;
    g_dialogText = &t;
    if (DialogBoxW(inst_, MAKEINTRESOURCEW(100), hwnd_, excludeProc) == IDOK) {
        set_.excludes = t;
        saveSettings();
        toast(L"Saved. Scan again (F5) to apply it.");
    }
}

static const wchar_t* kMenuKeys[] = {L"Software\\Classes\\Directory\\shell\\DiskCanopy", L"Software\\Classes\\Drive\\shell\\DiskCanopy"};

bool App::explorerMenuInstalled() const {
    HKEY k;
    if (RegOpenKeyExW(HKEY_CURRENT_USER, kMenuKeys[0], 0, KEY_READ, &k) != ERROR_SUCCESS) return false;
    RegCloseKey(k);
    return true;
}

void App::setExplorerMenu(bool on) {
    wchar_t exe[MAX_PATH * 2];
    GetModuleFileNameW(nullptr, exe, MAX_PATH * 2);
    bool ok = true;
    for (const wchar_t* key : kMenuKeys) {
        if (!on) {
            RegDeleteTreeW(HKEY_CURRENT_USER, key);
            continue;
        }
        const std::wstring label = L"Scan with DiskCanopy", icon = L"\"" + std::wstring(exe) + L"\",0";
        // "%1\." also works for drives, where "%1" ends in a backslash that would escape the quote.
        const std::wstring cmd = L"\"" + std::wstring(exe) + L"\" \"%1\\.\"";
        auto put = [&](const std::wstring& sub, const wchar_t* name, const std::wstring& v) {
            ok &= RegSetKeyValueW(HKEY_CURRENT_USER, sub.c_str(), name, REG_SZ, v.c_str(), static_cast<DWORD>((v.size() + 1) * 2)) == ERROR_SUCCESS;
        };
        put(key, nullptr, label);
        put(key, L"Icon", icon);
        put(std::wstring(key) + L"\\command", nullptr, cmd);
    }
    toast(!ok ? L"Windows did not allow this change." : on ? L"Added to the right-click menu of folders and drives" : L"Removed from the right-click menu", !ok);
}

void App::about() {
#ifndef DC_UITEST
    MessageBoxW(hwnd_,
                L"DiskCanopy 1.0\nShows what fills your disk.\n\n"
                L"Ctrl+O\tScan a folder\nF5\tScan again (Shift+F5: only the selected folder)\nEsc\tStop scanning\n"
                L"Ctrl+F\tSearch\nCtrl+1 … Ctrl+0\tSwitch views\nTab\tJump between tree and list\n"
                L"Backspace\tUp one folder\nAlt+Left\tBack\nEnter\tOpen\nDel\tMove to the Recycle Bin\n"
                L"Ctrl+C\tCopy path\nCtrl+E\tExport\nCtrl+S\tSave the scan\nAlt+Enter\tProperties\n\n"
                L"Search examples\n*.mp4; *.mkv\nsize:>1gb older:1y\next:zip,rar\ntype:folder node_modules\n/^IMG_\\d+/",
                L"About DiskCanopy", MB_OK);
#endif
}

}  // namespace ui
