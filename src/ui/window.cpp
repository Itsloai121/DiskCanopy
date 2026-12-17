// Window creation, input, timers and settings.
#include "app.h"

#include <commctrl.h>
#include <dwmapi.h>
#include <shellapi.h>
#include <windowsx.h>

#pragma comment(lib, "comctl32.lib")
#pragma comment(lib, "dwmapi.lib")
#pragma comment(lib, "gdi32.lib")
#pragma comment(lib, "user32.lib")

namespace ui {

enum Timer : UINT_PTR { tmLive = 1, tmSearch = 2, tmTip = 3, tmToast = 4, tmDrives = 5 };

// The real text box sits on top of the drawn one; keys that belong to the window are passed on.
static LRESULT CALLBACK editProc(HWND h, UINT m, WPARAM w, LPARAM l, UINT_PTR, DWORD_PTR) {
    if (m == WM_KEYDOWN && (w == VK_RETURN || w == VK_ESCAPE || w == VK_DOWN || w == VK_F5 || w == VK_F1)) {
        SendMessageW(GetParent(h), WM_KEYDOWN, w, l);
        return 0;
    }
    if (m == WM_KEYDOWN && GetKeyState(VK_CONTROL) < 0 && (w == 'F' || w == 'O' || w == 'E' || (w >= '0' && w <= '9'))) {
        SendMessageW(GetParent(h), WM_KEYDOWN, w, l);
        return 0;
    }
    if (m == WM_CHAR && (w == VK_RETURN || w == VK_ESCAPE)) return 0;
    if (m == WM_SETFOCUS || m == WM_KILLFOCUS) InvalidateRect(GetParent(h), nullptr, FALSE);
    return DefSubclassProc(h, m, w, l);
}

bool App::keyDown(int vk) const { return GetKeyState(vk) < 0; }

bool App::create(HINSTANCE inst, bool show, const std::wstring& dataDir) {
    inst_ = inst;
    dataDir_ = dataDir;
    visible_ = show;
    elevated_ = isElevated();
    for (auto& j : jobs_) j = std::make_shared<std::atomic<u64>>(0);
    for (int i = 0; i < kViews; ++i) {
        sort_[i] = 1;
        desc_[i] = true;
    }
    sort_[static_cast<int>(View::Types)] = 2;
    if (!shared_.init()) return false;
    loadSettings();
    drives_ = listVolumes();

    WNDCLASSEXW wc{sizeof wc};
    wc.style = CS_DBLCLKS;
    wc.lpfnWndProc = proc;
    wc.hInstance = inst;
    wc.hIcon = LoadIconW(inst, MAKEINTRESOURCEW(1));
    wc.hIconSm = static_cast<HICON>(LoadImageW(inst, MAKEINTRESOURCEW(1), IMAGE_ICON, GetSystemMetrics(SM_CXSMICON), GetSystemMetrics(SM_CYSMICON), 0));
    wc.hCursor = LoadCursorW(nullptr, IDC_ARROW);
    wc.lpszClassName = L"DiskCanopyWindow";
    RegisterClassExW(&wc);

    // A remembered position may be on a monitor that is gone.
    int x = set_.x, y = set_.y;
    if (x != CW_USEDEFAULT) {
        const RECT want{x, y, x + set_.w, y + set_.h};
        if (!MonitorFromRect(&want, MONITOR_DEFAULTTONULL)) x = y = CW_USEDEFAULT;
    }
    hwnd_ = CreateWindowExW(0, wc.lpszClassName, L"DiskCanopy", WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN, x, y, set_.w, set_.h, nullptr, nullptr, inst, this);
    if (!hwnd_) return false;
    edit_ = CreateWindowExW(0, L"EDIT", L"", WS_CHILD | ES_AUTOHSCROLL, 0, 0, 10, 10, hwnd_, nullptr, inst, nullptr);
    SetWindowSubclass(edit_, editProc, 1, 0);
    SendMessageW(edit_, EM_SETCUEBANNER, TRUE, reinterpret_cast<LPARAM>(L"Search files and folders"));
    SendMessageW(edit_, EM_SETLIMITTEXT, 500, 0);
    DragAcceptFiles(hwnd_, TRUE);
    scale_ = static_cast<float>(GetDpiForWindow(hwnd_)) / 96.0f;
    applyTheme();
    SetTimer(hwnd_, tmDrives, 5000, nullptr);
    if (show) {
        ShowWindow(hwnd_, set_.maximized ? SW_SHOWMAXIMIZED : SW_SHOWNORMAL);
        UpdateWindow(hwnd_);
    }
    return true;
}

int App::loop() {
    MSG m;
    while (GetMessageW(&m, nullptr, 0, 0) > 0) {
        TranslateMessage(&m);
        DispatchMessageW(&m);
    }
    return static_cast<int>(m.wParam);
}

void App::applyTheme() {
    bool dark = set_.theme == 2;
    if (set_.theme == 0) {
        DWORD v = 1, n = sizeof v;
        RegGetValueW(HKEY_CURRENT_USER, L"Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize", L"AppsUseLightTheme", RRF_RT_REG_DWORD, nullptr, &v, &n);
        dark = v == 0;
    }
    t_ = dark ? &darkTheme() : &lightTheme();
    const BOOL b = dark;
    DwmSetWindowAttribute(hwnd_, 20 /* DWMWA_USE_IMMERSIVE_DARK_MODE */, &b, sizeof b);
    const COLORREF cap = RGB((t_->window >> 16) & 255, (t_->window >> 8) & 255, t_->window & 255);
    DwmSetWindowAttribute(hwnd_, 35 /* DWMWA_CAPTION_COLOR, Windows 11 */, &cap, sizeof cap);
    // Dark pop-up menus. Undocumented but stable since Windows 10 1903; skipped if missing.
    if (HMODULE ux = LoadLibraryExW(L"uxtheme.dll", nullptr, LOAD_LIBRARY_SEARCH_SYSTEM32)) {
        using SetMode = int(WINAPI*)(int);
        using Flush = void(WINAPI*)();
        if (auto f = reinterpret_cast<SetMode>(GetProcAddress(ux, MAKEINTRESOURCEA(135)))) f(dark ? 2 : 3);
        if (auto f = reinterpret_cast<Flush>(GetProcAddress(ux, MAKEINTRESOURCEA(136)))) f();
    }
    if (editBrush_) DeleteObject(editBrush_);
    editBrush_ = CreateSolidBrush(RGB((t_->raised >> 16) & 255, (t_->raised >> 8) & 255, t_->raised & 255));
    if (editFont_) DeleteObject(editFont_);
    editFont_ = CreateFontW(-static_cast<int>(std::lround(12.5f * scale_)), 0, 0, 0, FW_NORMAL, 0, 0, 0, DEFAULT_CHARSET, 0, 0, CLEARTYPE_QUALITY, 0, L"Segoe UI");
    SendMessageW(edit_, WM_SETFONT, reinterpret_cast<WPARAM>(editFont_), TRUE);
    InvalidateRect(edit_, nullptr, TRUE);
    redraw();
}

void App::placeEdit() {
    const bool want = editRect_.w > 20 && !scans_.empty();
    if (!want) {
        if (IsWindowVisible(edit_)) ShowWindow(edit_, SW_HIDE);
        return;
    }
    const int x = static_cast<int>(std::lround(editRect_.x * scale_)), y = static_cast<int>(std::lround(editRect_.y * scale_));
    const int w = static_cast<int>(std::lround(editRect_.w * scale_)), h = static_cast<int>(std::lround(editRect_.h * scale_));
    RECT r;
    GetWindowRect(edit_, &r);
    MapWindowPoints(nullptr, hwnd_, reinterpret_cast<POINT*>(&r), 2);
    if (r.left != x || r.top != y || r.right - r.left != w || r.bottom - r.top != h || !(GetWindowLongW(edit_, GWL_STYLE) & WS_VISIBLE))
        SetWindowPos(edit_, nullptr, x, y, w, h, SWP_NOZORDER | SWP_NOACTIVATE | SWP_SHOWWINDOW);
}

// ---- Messages ----------------------------------------------------------------------------------

LRESULT CALLBACK App::proc(HWND h, UINT m, WPARAM w, LPARAM l) {
    if (m == WM_NCCREATE) {
        auto* self = static_cast<App*>(reinterpret_cast<CREATESTRUCTW*>(l)->lpCreateParams);
        self->hwnd_ = h;
        SetWindowLongPtrW(h, GWLP_USERDATA, reinterpret_cast<LONG_PTR>(self));
    }
    auto* self = reinterpret_cast<App*>(GetWindowLongPtrW(h, GWLP_USERDATA));
    return self ? self->handle(m, w, l) : DefWindowProcW(h, m, w, l);
}

LRESULT App::handle(UINT m, WPARAM w, LPARAM l) {
    // Sub-menus of the Windows context menu draw themselves and need these messages.
    if (shellMenu2_ && (m == WM_INITMENUPOPUP || m == WM_DRAWITEM || m == WM_MEASUREITEM || m == WM_MENUCHAR)) {
        ComPtr<IContextMenu3> c3;
        ComPtr<IContextMenu2> c2;
        LRESULT r = 0;
        if (SUCCEEDED(shellMenu2_.As(&c3)) && SUCCEEDED(c3->HandleMenuMsg2(m, w, l, &r))) return r;
        if (SUCCEEDED(shellMenu2_.As(&c2)) && SUCCEEDED(c2->HandleMenuMsg(m, w, l))) return 0;
    }
    const float x = static_cast<float>(GET_X_LPARAM(l)) / scale_, y = static_cast<float>(GET_Y_LPARAM(l)) / scale_;
    switch (m) {
        case WM_PAINT: {
            PAINTSTRUCT ps;
            BeginPaint(hwnd_, &ps);
            if (t_) paintWindow();
            EndPaint(hwnd_, &ps);
            placeEdit();
            if (animating_ && visible_ && !IsIconic(hwnd_)) redraw();
            return 0;
        }
        case WM_ERASEBKGND: return 1;
        case WM_SIZE:
            if (target_ && w != SIZE_MINIMIZED) {
                target_->Resize({static_cast<UINT32>(std::max(1, static_cast<int>(LOWORD(l)))), static_cast<UINT32>(std::max(1, static_cast<int>(HIWORD(l))))});
                redraw();
                UpdateWindow(hwnd_);
            }
            return 0;
        case WM_GETMINMAXINFO:
            reinterpret_cast<MINMAXINFO*>(l)->ptMinTrackSize = {static_cast<LONG>(760 * scale_), static_cast<LONG>(480 * scale_)};
            return 0;
        case WM_DPICHANGED: {
            scale_ = static_cast<float>(LOWORD(w)) / 96.0f;
            mapBitmap_.Reset();
            mapBitmapOf_ = nullptr;
            window_.reset();
            target_.Reset();
            const RECT* r = reinterpret_cast<RECT*>(l);
            SetWindowPos(hwnd_, nullptr, r->left, r->top, r->right - r->left, r->bottom - r->top, SWP_NOZORDER | SWP_NOACTIVATE);
            mapStale_ = true;
            applyTheme();
            return 0;
        }
        case WM_SETTINGCHANGE:
            if (set_.theme == 0 && l && wcscmp(reinterpret_cast<const wchar_t*>(l), L"ImmersiveColorSet") == 0) applyTheme();
            break;
        case WM_MOUSEMOVE: onMouseMove(x, y); return 0;
        case WM_MOUSELEAVE:
            tracking_ = false;
            mx_ = my_ = -1;
            hover_ = {};
            redraw();
            return 0;
        case WM_LBUTTONDOWN:
        case WM_LBUTTONDBLCLK: onButton(x, y, m == WM_LBUTTONDBLCLK, false); return 0;
        case WM_LBUTTONUP:
            if (drag_) {
                drag_ = 0;
                ReleaseCapture();
                redraw();
            }
            return 0;
        case WM_CAPTURECHANGED: drag_ = 0; return 0;
        case WM_RBUTTONUP: onButton(x, y, false, true); return 0;
        case WM_MOUSEWHEEL: {
            POINT p{GET_X_LPARAM(l), GET_Y_LPARAM(l)};
            ScreenToClient(hwnd_, &p);
            onWheel(static_cast<float>(p.x) / scale_, static_cast<float>(p.y) / scale_, static_cast<float>(GET_WHEEL_DELTA_WPARAM(w)) / WHEEL_DELTA);
            return 0;
        }
        case WM_XBUTTONUP:
            if (GET_XBUTTON_WPARAM(w) == XBUTTON1) onKey(VK_BROWSER_BACK);
            return TRUE;
        case WM_SETCURSOR:
            if (LOWORD(l) == HTCLIENT && reinterpret_cast<HWND>(w) == hwnd_) {
                SetCursor(LoadCursorW(nullptr, hover_.id == idSplitter || drag_ == idSplitter ? IDC_SIZEWE : IDC_ARROW));
                return TRUE;
            }
            break;
        case WM_KEYDOWN:
            if (onKey(w)) return 0;
            break;
        case WM_SYSKEYDOWN:
            if (w == VK_RETURN && sel_) return properties(pathOf(sel_)), 0;
            if (w == VK_LEFT) return onKey(VK_BROWSER_BACK), 0;
            if (w == VK_UP) return onKey(VK_BACK), 0;
            break;
        case WM_CHAR: onChar(static_cast<wchar_t>(w)); return 0;
        case WM_COMMAND:
            if (reinterpret_cast<HWND>(l) == edit_ && HIWORD(w) == EN_CHANGE) {
                SetTimer(hwnd_, tmSearch, 220, nullptr);
                redraw();
            }
            return 0;
        case WM_CTLCOLOREDIT: {
            const HDC dc = reinterpret_cast<HDC>(w);
            SetTextColor(dc, RGB((t_->text >> 16) & 255, (t_->text >> 8) & 255, t_->text & 255));
            SetBkColor(dc, RGB((t_->raised >> 16) & 255, (t_->raised >> 8) & 255, t_->raised & 255));
            return reinterpret_cast<LRESULT>(editBrush_);
        }
        case WM_DROPFILES: {
            const HDROP d = reinterpret_cast<HDROP>(w);
            const UINT n = DragQueryFileW(d, 0xFFFFFFFF, nullptr, 0);
            for (UINT i = 0; i < n; ++i) {
                std::wstring p(DragQueryFileW(d, i, nullptr, 0), L'\0');
                DragQueryFileW(d, i, p.data(), static_cast<UINT>(p.size()) + 1);
                if (equalsNoCase(extensionOf(p), L"dcscan")) {
                    openSaved(p);
                    continue;
                }
                const DWORD a = GetFileAttributesW(longPath(p).c_str());
                if (a != INVALID_FILE_ATTRIBUTES && (a & FILE_ATTRIBUTE_DIRECTORY)) startScan(p);
            }
            DragFinish(d);
            return 0;
        }
        case WM_TIMER: onTimer(w); return 0;
        case WM_APP_CALL: {
            std::unique_ptr<std::function<void()>> f(reinterpret_cast<std::function<void()>*>(l));
            (*f)();
            return 0;
        }
        case WM_APP_SCANDONE: onScanDone(static_cast<int>(w)); return 0;
        case WM_CLOSE:
            saveSettings();
            DestroyWindow(hwnd_);
            return 0;
        case WM_DESTROY: {
            for (auto& j : jobs_) ++*j;
            for (auto& e : scans_) e.scan->cancel();
            const u64 until = GetTickCount64() + 3000;
            while (*jobsRunning_ > 0 && GetTickCount64() < until) Sleep(5);
            PostQuitMessage(0);
            return 0;
        }
        default: break;
    }
    return DefWindowProcW(hwnd_, m, w, l);
}

const Hot* App::hotAt(float x, float y) const {
    for (size_t i = hots_.size(); i-- > 0;)
        if (hots_[i].r.has(x, y)) return &hots_[i];
    return nullptr;
}

void App::onMouseMove(float x, float y) {
    if (!tracking_ && visible_) {
        TRACKMOUSEEVENT t{sizeof t, TME_LEAVE, hwnd_, 0};
        tracking_ = TrackMouseEvent(&t) != FALSE;
    }
    mx_ = x;
    my_ = y;
    if (drag_ == idSplitter) {
        RECT rc;
        GetClientRect(hwnd_, &rc);
        const float w = static_cast<float>(rc.right) / scale_ - 16;
        set_.split = std::clamp((x - 8) / w, 0.18f, 0.80f);
        return redraw();
    }
    if (drag_ == idTreeBar || drag_ == idTableBar) {
        Scroller& s = drag_ == idTreeBar ? treeScroll_ : tableScroll_;
        const R t = drag_ == idTreeBar ? treeTrack_ : tableTrack_;
        const float h = std::max(28.0f, t.h * s.view / std::max(1.0f, s.content));
        s.jump((y - dragOffset_ - t.y) / std::max(1.0f, t.h - h) * s.limit());
        return redraw();
    }
    const Hot* h = hotAt(x, y);
    const bool same = h ? (hover_.id == h->id && hover_.arg == h->arg) : hover_.id == idNone;
    if (!same) {
        const bool cursor = (h && h->id == idSplitter) != (hover_.id == idSplitter);
        hover_ = h ? *h : Hot{};
        hoverSince_ = GetTickCount64();
        if (cursor) SetCursor(LoadCursorW(nullptr, hover_.id == idSplitter ? IDC_SIZEWE : IDC_ARROW));
        redraw();
    } else if (hover_.id == idMap || hover_.id == idHistoryPlot || view_ == View::Chart || !hover_.tip.empty()) {
        redraw();
    }
}

void App::onWheel(float x, float y, float delta) {
    UINT lines = 3;
    SystemParametersInfoW(SPI_GETWHEELSCROLLLINES, 0, &lines, 0);
    Scroller* s = treeBody_.has(x, y) ? &treeScroll_ : tableBody_.has(x, y) ? &tableScroll_ : nullptr;
    if (!s) return;
    s->by(lines == WHEEL_PAGESCROLL ? -delta * s->view : -delta * static_cast<float>(lines) * kRowH);
    redraw();
}

void App::onButton(float x, float y, bool twice, bool right) {
    mx_ = x;
    my_ = y;
    const Hot* found = hotAt(x, y);
    const Hot h = found ? *found : Hot{};
    if (h.id != idSearch) SetFocus(hwnd_);
    POINT screen{static_cast<LONG>(x * scale_), static_cast<LONG>(y * scale_)};
    ClientToScreen(hwnd_, &screen);
    hoverSince_ = GetTickCount64();

    auto mapItem = [&]() -> u32 {
        const TreemapItem* i = map_ && mapRect_.w > 0 ? map_->hit((x - mapRect_.x) * static_cast<float>(map_->width) / mapRect_.w,
                                                                  (y - mapRect_.y) * static_cast<float>(map_->height) / mapRect_.h)
                                                      : nullptr;
        return i ? i->node : kNone;
    };
    if (right) {
        if (h.id == idTreeRow || h.id == idTreeChevron) {
            const TreeRow row = rows_[h.arg];
            treeFocus_ = true;
            select(row.ref, false);
            itemMenu({row.ref.node}, row.ref.scan, screen);
        } else if (h.id == idTableRow || h.id == idTableCheck) {
            treeFocus_ = false;
            if (h.arg < static_cast<int>(lines_.size()) && lines_[h.arg].node != kNone) {
                if (!picked_.count(h.arg)) {
                    picked_ = {h.arg};
                    focusLine_ = anchorLine_ = h.arg;
                    redraw();
                }
                itemMenu(pickedNodes(), sel_.scan, screen);
            }
        } else if (h.id == idMap) {
            if (const u32 n = mapItem(); n != kNone) {
                mapPick_ = n;
                redraw();
                itemMenu({n}, mapScan_, screen);
            }
        } else if (h.id == idChartItem && h.arg < static_cast<int>(chartNodes_.size()) && chartNodes_[h.arg] != kNone) {
            itemMenu({chartNodes_[h.arg]}, sel_.scan, screen);
        }
        return;
    }

    switch (h.id) {
        case idSplitter:
        case idTreeBar:
        case idTableBar: {
            drag_ = h.id;
            SetCapture(hwnd_);
            drag_ = h.id;  // SetCapture can clear it through WM_CAPTURECHANGED
            if (h.id != idSplitter) {
                Scroller& s = h.id == idTreeBar ? treeScroll_ : tableScroll_;
                const R t = h.id == idTreeBar ? treeTrack_ : tableTrack_;
                const float th = std::max(28.0f, t.h * s.view / std::max(1.0f, s.content));
                const float ty = t.y + (t.h - th) * (s.limit() > 0 ? s.pos / s.limit() : 0);
                dragOffset_ = y >= ty && y < ty + th ? y - ty : th / 2;
                onMouseMove(x, y);
            }
            return;
        }
        case idTreeChevron:
            treeFocus_ = true;
            return toggle(h.arg);
        case idTreeRow: {
            treeFocus_ = true;
            const TreeRow row = rows_[h.arg];
            if (row.group) return toggle(h.arg);
            if (twice && row.canOpen) return toggle(h.arg);
            if (twice && !store(row.ref)->isDir(row.ref.node)) return openPath(pathOf(row.ref));
            return select(row.ref, false);
        }
        case idTableCheck:
            treeFocus_ = false;
            if (!picked_.erase(h.arg)) picked_.insert(h.arg);
            focusLine_ = anchorLine_ = h.arg;
            return redraw();
        case idTableRow: {
            treeFocus_ = false;
            if (h.arg >= static_cast<int>(lines_.size())) return;
            if (keyDown(VK_SHIFT) && anchorLine_ >= 0) {
                if (!keyDown(VK_CONTROL)) picked_.clear();
                for (int i = std::min(anchorLine_, h.arg); i <= std::max(anchorLine_, h.arg); ++i)
                    if (i < static_cast<int>(lines_.size()) && !lines_[i].header) picked_.insert(i);
            } else if (keyDown(VK_CONTROL)) {
                if (!picked_.erase(h.arg)) picked_.insert(h.arg);
                anchorLine_ = h.arg;
            } else {
                // Ticked duplicates survive a click meant only to look at one of them.
                if (view_ != View::Dupes || picked_.size() <= 1) picked_ = {h.arg};
                anchorLine_ = h.arg;
            }
            focusLine_ = h.arg;
            if (twice) onKey(VK_RETURN);
            return redraw();
        }
        case idMap: {
            treeFocus_ = false;
            const u32 n = mapItem();
            if (n == kNone) return;
            if (!twice) {
                mapPick_ = n;
                return redraw();
            }
            // Go one level down, towards the double-clicked item.
            const Store* s = store(sel_);
            u32 child = n;
            while (s->node(child).parent != kNone && s->node(child).parent != map_->root) child = s->node(child).parent;
            if (s->isDir(child)) select({sel_.scan, child});
            else openPath(s->path(n));
            return;
        }
        case idChartItem:
            if (h.arg < static_cast<int>(chartNodes_.size()) && chartNodes_[h.arg] != kNone) {
                const Ref r{sel_.scan, chartNodes_[h.arg]};
                if (store(r)->isDir(r.node)) select(r);
            }
            return;
        case idNone: return;
        default: command(h.id, h.arg, screen);
    }
}

bool App::onKey(WPARAM key) {
    const bool ctrl = keyDown(VK_CONTROL), shift = keyDown(VK_SHIFT);
    if (ctrl) {
        if (key >= '1' && key <= '9' && !scans_.empty()) return setView(static_cast<View>(key - '1')), true;
        if (key == '0' && !scans_.empty()) return setView(View::Search), true;
        switch (key) {
            case 'O': return pickFolder(), true;
            case 'F':
                if (!scans_.empty()) {
                    SetFocus(edit_);
                    SendMessageW(edit_, EM_SETSEL, 0, -1);
                }
                return true;
            case 'E': if (sel_) exportFolders(false); return true;
            case 'S': saveScan(); return true;
            case 'R': key = VK_F5; break;
            case 'A':
                if (!treeFocus_) {
                    for (int i = 0; i < static_cast<int>(lines_.size()); ++i)
                        if (!lines_[i].header && lines_[i].node != kNone && view_ != View::Dupes) picked_.insert(i);
                    redraw();
                }
                return true;
            case 'C': {
                std::wstring t;
                if (!treeFocus_ && !picked_.empty()) {
                    const Store* s = store(sel_);
                    for (u32 n : pickedNodes()) t += (t.empty() ? L"" : L"\r\n") + s->path(n);
                } else {
                    t = pathOf(sel_);
                }
                if (!t.empty()) {
                    copyText(t);
                    toast(L"Path copied");
                }
                return true;
            }
            default: break;
        }
    }
    Entry* e = current();
    switch (key) {
        case VK_F1: about(); return true;
        case VK_F5:
            if (e) refreshItem(treeFocus_ && !shift ? Ref{e->id, 0} : sel_);
            return true;
        case VK_ESCAPE:
            if (e && e->scan->running()) {
                e->scan->cancel();
            } else if (GetWindowTextLengthW(edit_) > 0) {
                SetWindowTextW(edit_, L"");
            }
            SetFocus(hwnd_);
            return true;
        case VK_TAB:
            treeFocus_ = !treeFocus_;
            if (!treeFocus_ && focusLine_ < 0 && !lines_.empty()) {
                focusLine_ = anchorLine_ = lines_[0].header ? 1 : 0;
                picked_ = {focusLine_};
            }
            redraw();
            return true;
        case VK_BROWSER_BACK:
            while (!back_.empty()) {
                const Ref r = back_.back();
                back_.pop_back();
                const Store* s = store(r);
                if (!s || s->removed(r.node)) continue;
                select(r, true, false);
                break;
            }
            return true;
        case VK_BACK:
            if (e && sel_.node != 0) select({e->id, e->scan->store().node(sel_.node).parent});
            return true;
        default: break;
    }
    if (GetFocus() == edit_) {
        if (key == VK_RETURN || key == VK_DOWN) {
            KillTimer(hwnd_, tmSearch);
            if (key == VK_RETURN) runSearch();
            treeFocus_ = false;
            SetFocus(hwnd_);
            if (!lines_.empty()) {
                focusLine_ = anchorLine_ = 0;
                picked_ = {0};
            }
            redraw();
        }
        return true;
    }
    if (!e) return false;

    auto page = [](const Scroller& s) { return std::max(1, static_cast<int>(s.view / kRowH) - 1); };
    if (treeFocus_) {
        if (rows_.empty()) return false;
        int i = -1;
        for (size_t k = 0; k < rows_.size(); ++k)
            if (rows_[k].ref == sel_ && !rows_[k].group) i = static_cast<int>(k);
        auto go = [&](int to, int step) {
            to = std::clamp(to, 0, static_cast<int>(rows_.size()) - 1);
            while (to > 0 && to < static_cast<int>(rows_.size()) - 1 && rows_[to].group && !rows_[to].open) to += step;
            while (rows_[to].group && to > 0) --to;
            select(rows_[to].ref, false);
        };
        switch (key) {
            case VK_UP: {
                int to = i - 1;
                while (to > 0 && rows_[to].group) --to;
                return go(to, -1), true;
            }
            case VK_DOWN: {
                int to = i + 1;
                while (to < static_cast<int>(rows_.size()) && rows_[to].group) ++to;
                if (to < static_cast<int>(rows_.size())) select(rows_[to].ref, false);
                return true;
            }
            case VK_PRIOR: return go(i - page(treeScroll_), -1), true;
            case VK_NEXT: return go(i + page(treeScroll_), 1), true;
            case VK_HOME: return go(0, 1), true;
            case VK_END: return go(static_cast<int>(rows_.size()) - 1, -1), true;
            case VK_RIGHT:
            case VK_ADD:
                if (i >= 0 && !rows_[i].open) toggle(i, 1);
                else if (key == VK_RIGHT && i >= 0 && rows_[i].open) onKey(VK_DOWN);
                return true;
            case VK_LEFT:
            case VK_SUBTRACT:
                if (i >= 0 && rows_[i].open) toggle(i, 0);
                else if (key == VK_LEFT && sel_.node != 0) onKey(VK_BACK);
                return true;
            case VK_RETURN:
                if (i >= 0 && rows_[i].canOpen) toggle(i);
                else openPath(pathOf(sel_));
                return true;
            case VK_DELETE: removeItems({sel_.node}, sel_.scan, shift); return true;
            case VK_APPS:
            case VK_F10: {
                if (key == VK_F10 && !shift) return false;
                POINT p{static_cast<LONG>((treeBody_.x + 60) * scale_), static_cast<LONG>((treeBody_.y + static_cast<float>(std::max(i, 0) + 1) * kRowH - treeScroll_.pos) * scale_)};
                ClientToScreen(hwnd_, &p);
                itemMenu({sel_.node}, sel_.scan, p);
                return true;
            }
            default: return false;
        }
    }

    if (view_ == View::Map) {
        if (key == VK_DELETE && mapPick_ != kNone) return removeItems({mapPick_}, mapScan_, shift), true;
        if (key == VK_RETURN && mapPick_ != kNone) {
            const Store* s = store(sel_);
            if (s->isDir(mapPick_)) select({sel_.scan, mapPick_});
            else openPath(s->path(mapPick_));
            return true;
        }
        return false;
    }
    const int n = static_cast<int>(lines_.size());
    if (n == 0) return false;
    auto move = [&](int to, int step) {
        to = std::clamp(to, 0, n - 1);
        while (to >= 0 && to < n && lines_[to].header) to += step;
        if (to < 0 || to >= n) return;
        focusLine_ = to;
        if (view_ != View::Dupes) {
            picked_.clear();
            if (shift && anchorLine_ >= 0)
                for (int k = std::min(anchorLine_, to); k <= std::max(anchorLine_, to); ++k) picked_.insert(k);
            else {
                picked_ = {to};
                anchorLine_ = to;
            }
        }
        tableScroll_.show(static_cast<float>(to) * kRowH, kRowH);
        redraw();
    };
    switch (key) {
        case VK_UP: return move(focusLine_ - 1, -1), true;
        case VK_DOWN: return move(focusLine_ + 1, 1), true;
        case VK_PRIOR: return move(focusLine_ - page(tableScroll_), -1), true;
        case VK_NEXT: return move(focusLine_ + page(tableScroll_), 1), true;
        case VK_HOME: return move(0, 1), true;
        case VK_END: return move(n - 1, -1), true;
        case VK_SPACE:
            if (focusLine_ >= 0 && !lines_[focusLine_].header) {
                if (!picked_.erase(focusLine_)) picked_.insert(focusLine_);
                redraw();
            }
            return true;
        case VK_DELETE: removeItems(pickedNodes(), sel_.scan, shift); return true;
        case VK_RETURN: {
            if (focusLine_ < 0 || focusLine_ >= n) return true;
            const Line l = lines_[focusLine_];
            const Store* s = store(sel_);
            if (view_ == View::Types && l.index >= 0) {  // list the files of this type
                SetWindowTextW(edit_, breakdown_.types[l.index].ext.empty() ? L"" : (L"ext:" + breakdown_.types[l.index].ext).c_str());
                KillTimer(hwnd_, tmSearch);
                runSearch();
            } else if (l.node != kNone) {
                if (s->isDir(l.node)) select({sel_.scan, l.node});
                else openPath(s->path(l.node));
            }
            return true;
        }
        default: return false;
    }
}

void App::onChar(wchar_t c) {
    if (c < 32 || keyDown(VK_CONTROL) || !treeFocus_ || rows_.empty()) return;
    // Type the start of a name to jump to it, as in Explorer.
    const u64 now = GetTickCount64();
    if (now - typedAt_ > 900) typed_.clear();
    typedAt_ = now;
    typed_.push_back(lowerChar(c));
    const int n = static_cast<int>(rows_.size());
    const int at = std::max(0, rowOf(sel_));
    for (int k = typed_.size() == 1 ? 1 : 0; k < n + 1; ++k) {
        const TreeRow& r = rows_[(at + k) % n];
        if (r.group) continue;
        const std::wstring_view name = store(r.ref)->name(r.ref.node);
        if (name.size() >= typed_.size() && equalsNoCase(name.substr(0, typed_.size()), typed_)) return select(r.ref, false);
    }
}

void App::onTimer(UINT_PTR id) {
    switch (id) {
        case tmLive: {
            bool any = false;
            for (auto& e : scans_) any |= e.scan->running();
            const bool busy = dupesBusy_ || ownersBusy_;
            if (!any && !busy) KillTimer(hwnd_, tmLive);
            if (any && !IsIconic(hwnd_)) {
                rebuildTree();
                Entry* e = current();
                const u64 now = GetTickCount64();
                // Charts are heavier than numbers, so they follow at a slower pace.
                if (e && e->scan->running() && now - lastLive_ > 1500 && !breakdownBusy_ && !mapBusy_) {
                    lastLive_ = now;
                    refreshView(true);
                }
            }
            redraw();
            break;
        }
        case tmSearch:
            KillTimer(hwnd_, tmSearch);
            runSearch();
            break;
        case tmTip:
            KillTimer(hwnd_, tmTip);
            redraw();
            break;
        case tmDrives:
            if (visible_ && !IsIconic(hwnd_)) {
                auto v = listVolumes();
                const bool same = v.size() == drives_.size() && std::equal(v.begin(), v.end(), drives_.begin(), [](auto& a, auto& b) { return a.root == b.root && a.label == b.label && formatSize(a.free) == formatSize(b.free); });
                if (!same) {
                    drives_ = std::move(v);
                    redraw();
                }
            }
            if (!toast_.empty() && GetTickCount64() > toastUntil_) redraw();
            break;
        default: break;
    }
}

// ---- Scans -------------------------------------------------------------------------------------

void App::startScan(const std::wstring& path) {
    const std::wstring root = normalizeRoot(path);
    if (root.empty()) return;
    for (auto& e : scans_)
        if (!e.saved && equalsNoCase(e.scan->root(), root)) {
            select({e.id, 0});
            return refreshItem({e.id, 0});
        }
    ScanOptions o;
    o.excludes = splitList(set_.excludes);
    Entry e{nextId_++, std::make_shared<Scan>(root, o)};
    e.scan->onDone = [h = hwnd_, id = e.id] { PostMessageW(h, WM_APP_SCANDONE, static_cast<WPARAM>(id), 0); };
    const int id = e.id;
    const auto scan = e.scan;
    scans_.push_back(std::move(e));
    open_.insert(static_cast<u64>(id) << 34);
    rebuildTree();
    select({id, 0}, false);
    treeFocus_ = true;
    lastLive_ = GetTickCount64() - 1000;
    scan->start();
    SetTimer(hwnd_, tmLive, 150, nullptr);
    redraw();
}

void App::openSaved(const std::wstring& file) {
    toast(L"Opening " + file.substr(file.find_last_of(L'\\') + 1) + L"…");
    launch(jobFile, [this, file](const Cancel&) -> std::function<void()> {
        auto err = std::make_shared<std::wstring>();
        std::shared_ptr<Scan> s = loadSnapshot(file, *err);
        return [this, s, err] {
            if (!s) return toast(*err, true);
            toast_.clear();
            Entry e{nextId_++, s, true, true};
            const int id = e.id;
            scans_.push_back(std::move(e));
            open_.insert(static_cast<u64>(id) << 34);
            rebuildTree();
            select({id, 0}, false);
        };
    });
}

void App::onScanDone(int id) {
    Entry* e = entry(id);
    if (!e || e->scan->running()) return;
    Scan& c = *e->scan;
    if (const auto r = reopen_.find(id); r != reopen_.end()) {
        for (const std::wstring& p : r->second) {
            const u32 n = c.store().findPath(p);
            if (n != kNone) open_.insert((static_cast<u64>(id) << 34) | (static_cast<u64>(n) << 1));
        }
        reopen_.erase(r);
    }
    rebuildTree();
    if (const auto r = reselect_.find(id); r != reselect_.end()) {
        std::wstring p = r->second;
        reselect_.erase(r);
        u32 n = kNone;
        while ((n = c.store().findPath(p)) == kNone && p.size() > c.root().size()) p.resize(p.find_last_of(L'\\'));
        sel_ = {};
        select({id, n == kNone ? 0 : n}, true, false);
    }
    if (compareScan_ == id) compare_ = std::make_shared<Comparison>(e->scan, std::shared_ptr<const Scan>(compare_, &compare_->before()));
    if (sel_.scan == id) refreshView(true);
    if (c.state() == ScanState::Done && set_.keepHistory && !e->saved) appendHistory(dataDir_ + L"\\history.tsv", c);
    if (c.state() == ScanState::Failed) toast(c.error(), true);
    if (view_ == View::History && sel_.scan == id) refreshView(false);
    drives_ = listVolumes();
    redraw();
}

// ---- Settings ----------------------------------------------------------------------------------

void App::loadSettings() {
    std::string data;
    if (!readFile(dataDir_ + L"\\settings.ini", data)) return;
    for (const std::wstring& line : splitList(fromUtf8(data), L'\n')) {
        const size_t eq = line.find(L'=');
        if (eq == std::wstring::npos) continue;
        const std::wstring k = line.substr(0, eq), v = line.substr(eq + 1);
        const int n = _wtoi(v.c_str());
        if (k == L"theme") set_.theme = std::clamp(n, 0, 2);
        else if (k == L"unit") set_.unit = static_cast<Unit>(std::clamp(n, 0, 5));
        else if (k == L"metric") set_.metric = static_cast<Metric>(std::clamp(n, 0, 2));
        else if (k == L"split") set_.split = std::clamp(static_cast<float>(n) / 1000.0f, 0.18f, 0.80f);
        else if (k == L"donut") set_.donut = n != 0;
        else if (k == L"history") set_.keepHistory = n != 0;
        else if (k == L"dupmin") set_.dupMin = std::max<u64>(1, wcstoull(v.c_str(), nullptr, 10));
        else if (k == L"excludes") set_.excludes = v;
        else if (k == L"view") view_ = static_cast<View>(std::clamp(n, 0, kViews - 2));
        else if (k == L"x") set_.x = n;
        else if (k == L"y") set_.y = n;
        else if (k == L"w") set_.w = std::clamp(n, 600, 10000);
        else if (k == L"h") set_.h = std::clamp(n, 400, 10000);
        else if (k == L"max") set_.maximized = n != 0;
    }
}

void App::saveSettings() {
    WINDOWPLACEMENT p{sizeof p};
    if (GetWindowPlacement(hwnd_, &p)) {
        const RECT& r = p.rcNormalPosition;
        set_.x = r.left;
        set_.y = r.top;
        set_.w = r.right - r.left;
        set_.h = r.bottom - r.top;
        set_.maximized = p.showCmd == SW_SHOWMAXIMIZED;
    }
    std::wstring s;
    auto put = [&](const wchar_t* k, long long v) { s += std::wstring(k) + L"=" + std::to_wstring(v) + L"\n"; };
    put(L"theme", set_.theme);
    put(L"unit", static_cast<int>(set_.unit));
    put(L"metric", static_cast<int>(set_.metric));
    put(L"split", static_cast<int>(set_.split * 1000));
    put(L"donut", set_.donut);
    put(L"history", set_.keepHistory);
    put(L"dupmin", static_cast<long long>(set_.dupMin));
    put(L"view", view_ == View::Search ? 0 : static_cast<int>(view_));
    put(L"x", set_.x);
    put(L"y", set_.y);
    put(L"w", set_.w);
    put(L"h", set_.h);
    put(L"max", set_.maximized);
    s += L"excludes=" + set_.excludes + L"\n";
    std::wstring err;
    writeFile(dataDir_ + L"\\settings.ini", toUtf8(s), err);
}

}  // namespace ui
