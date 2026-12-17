// Everything that draws. Each frame also records the clickable areas it drew (hots_).
#include "app.h"

namespace ui {

// Category and series colours come from a palette checked for colour-blind separation in both themes.
const Theme& darkTheme() {
    static const Theme t = {0xFF14181B, 0xFF1A1F23, 0xFF22292E, 0xFF2A3238, 0xFF2D353B, 0xFFE9EEEC, 0xFF97A5A3,
                            0xFF3DBB86, 0xFF0B1F16, 0xFF2F8F69, 0xFF24473A, 0xFFEB6263, 0xFF3DBB86, 0xFF262D32,
                            {0xFF338CED, 0xFFE76624, 0xFF00A888, 0xFFD28E05, 0xFFE24D8B, 0xFF0AAC23, 0xFF9887EF, 0xFF7C8A91},
                            {0xFF338CED, 0xFFE76624, 0xFF00A888, 0xFFD28E05, 0xFFE24D8B, 0xFF0AAC23, 0xFF9887EF, 0xFF6C787F},
                            true};
    return t;
}
const Theme& lightTheme() {
    static const Theme t = {0xFFF1F5F3, 0xFFFFFFFF, 0xFFFFFFFF, 0xFFE8EFEB, 0xFFD9E2DD, 0xFF1A2421, 0xFF5C6B66,
                            0xFF178059, 0xFFFFFFFF, 0xFF7CCBAA, 0xFFD3EEE2, 0xFFC93435, 0xFF13744F, 0xFFE9EFEC,
                            {0xFF257DE0, 0xFFF47230, 0xFF00B894, 0xFFF2A600, 0xFFEE7FAC, 0xFF008A17, 0xFF6A4CE2, 0xFF93A19C},
                            {0xFF257DE0, 0xFFF47230, 0xFF00B894, 0xFFF2A600, 0xFFEE7FAC, 0xFF008A17, 0xFF6A4CE2, 0xFFA5B1AD},
                            false};
    return t;
}

namespace glyph {
constexpr wchar_t Folder = 0xE8B7, Add = 0xE710, Refresh = 0xE72C, Stop = 0xE71A, Down = 0xE70D, Right = 0xE76C, Search = 0xE721,
                  Export = 0xEDE1, Shield = 0xEA18, Sun = 0xE706, Moon = 0xE708, More = 0xE712, Up = 0xE74A, Map = 0xE80A, Pie = 0xEB05,
                  List = 0xE8FD, Tag = 0xE8EC, Clock = 0xE823, Sort = 0xE8CB, People = 0xE716, History = 0xE81C, Copies = 0xE8C8,
                  Close = 0xE711, Delete = 0xE74D, Warning = 0xE7BA, Info = 0xE946, Check = 0xE73E, Levels = 0xE8A9, SortUp = 0xE70E,
                  Open = 0xE8E5;
}

static double ratio(u64 a, u64 b) { return b ? std::clamp(static_cast<double>(a) / static_cast<double>(b), 0.0, 1.0) : 0.0; }

void App::hot(R r, int id, int arg, std::wstring tip) { hots_.push_back({r, id, arg, std::move(tip)}); }

void App::bar(R r, double f, Color c) {
    if (f <= 0 || r.w <= 0) return;
    const float w = std::max(2.0f, static_cast<float>(r.w * std::min(f, 1.0)));
    g_->round({r.x, r.y, w, r.h}, std::min(3.0f, w / 2), c);
}

bool App::button(R r, int id, wchar_t icon, std::wstring_view label, bool strong, bool on, std::wstring tip, bool menu) {
    const bool h = isHot(id);
    const Color back = strong ? mix(t_->accent, t_->dark ? 0xFFFFFFFF : 0xFF000000, h ? 0.12f : 0.0f)
                       : on   ? t_->selection
                       : h    ? t_->hover
                              : 0;
    if (back) g_->round(r, 6, back);
    const Color ink = strong ? t_->accentText : t_->text;
    float x = r.x;
    if (icon) {
        const bool only = label.empty() && !menu;
        g_->icon(icon, {only ? r.x : r.x + 8, r.y, only ? r.w : 20, r.h}, ink);
        x += 34;
    } else {
        x += 11;
    }
    if (!label.empty()) g_->text(label, {x, r.y, r.right() - x - (menu ? 20 : 6), r.h}, ink, strong ? Font::Semi : Font::Body);
    if (menu) g_->icon(glyph::Down, {r.right() - 22, r.y + 1, 16, r.h}, ink, Font::IconSmall);
    hot(r, id, 0, std::move(tip));
    return h;
}

void App::scrollbar(R track, Scroller& s, int id) {
    if (s.limit() <= 0.5f) return;
    const float h = std::max(28.0f, track.h * s.view / s.content);
    const float y = track.y + (track.h - h) * (s.pos / s.limit());
    const bool live = hover_.id == id || drag_ == id;
    const float w = live ? 8.0f : 5.0f;
    g_->round({track.right() - w - 2, y, w, h}, w / 2, withAlpha(t_->muted, live ? 0.75f : 0.42f));
    hot(track, id);
}

std::wstring App::fileIconKey(const Store& s, u32 n) const {
    if (n == 0 && s.name(0).size() == 3) return L"drive:" + std::wstring(s.name(0));
    if (s.isDir(n)) return L"folder";
    return L"file:" + toLower(extensionOf(s.name(n)));
}

void App::paintEmpty(R r, wchar_t icon, std::wstring_view title, std::wstring_view text) {
    const float y = r.y + r.h * 0.40f;
    g_->icon(icon, {r.x, y - 62, r.w, 44}, withAlpha(t_->muted, 0.7f), Font::IconBig);
    g_->text(title, {r.x + 16, y - 12, r.w - 32, 26}, t_->text, Font::Title, Align::Center);
    g_->text(text, {r.x + 16, y + 16, r.w - 32, 20}, t_->muted, Font::Body, Align::Center);
}

void App::paintProgress(R r, double f, std::wstring_view label) {
    const float w = std::min(r.w - 60, 360.0f), x = r.x + (r.w - w) / 2, y = r.y + r.h * 0.42f;
    g_->text(label, {r.x + 16, y - 30, r.w - 32, 22}, t_->text, Font::Body, Align::Center);
    g_->round({x, y, w, 6}, 3, t_->hover);
    if (f >= 0) {
        bar({x, y, w, 6}, f, t_->accent);
    } else {
        // Unknown length: a segment that glides back and forth.
        const double p = 0.5 - 0.5 * std::cos(static_cast<double>(GetTickCount64() % 1600) / 1600.0 * 6.28318);
        g_->round({x + static_cast<float>(p) * w * 0.72f, y, w * 0.28f, 6}, 3, t_->accent);
        animating_ = true;
    }
}

// ---- Frame -------------------------------------------------------------------------------------

void App::paintWindow() {
    if (!target_) {
        RECT rc;
        GetClientRect(hwnd_, &rc);
        ComPtr<ID2D1HwndRenderTarget> t;
        const auto props = D2D1::RenderTargetProperties(D2D1_RENDER_TARGET_TYPE_DEFAULT, D2D1::PixelFormat(), 96 * scale_, 96 * scale_);
        const D2D1_SIZE_U px{static_cast<UINT32>(std::max(1L, rc.right)), static_cast<UINT32>(std::max(1L, rc.bottom))};
        if (FAILED(shared_.d2d->CreateHwndRenderTarget(props, D2D1::HwndRenderTargetProperties(hwnd_, px), &t))) return;
        target_ = t;
        window_ = std::make_unique<Gfx>(shared_, t, scale_);
    }
    target_->BeginDraw();
    const D2D1_SIZE_F sz = target_->GetSize();
    paint(*window_, sz.width, sz.height);
    if (target_->EndDraw() == D2DERR_RECREATE_TARGET) {
        mapBitmap_.Reset();
        mapBitmapOf_ = nullptr;
        window_.reset();
        target_.Reset();
        redraw();
    }
}

void App::paint(Gfx& g, float w, float h) {
    g_ = &g;
    hots_.clear();
    const u64 now = GetTickCount64();
    const float dt = lastFrame_ ? std::min(0.05f, static_cast<float>(now - lastFrame_) / 1000.0f) : 0.016f;
    lastFrame_ = now;
    animating_ = false;
    for (Scroller* s : {&treeScroll_, &tableScroll_}) {
        const float d = s->target - s->pos;
        if (std::abs(d) < 0.5f) {
            s->pos = s->target;
        } else {
            s->pos += d * (1 - std::exp(-dt * 22));
            animating_ = true;
        }
    }
    g.fill({0, 0, w, h}, t_->window);
    treeBody_ = tableBody_ = mapRect_ = {};
    editRect_ = {};

    paintToolbar({0, 0, w, 52});
    const R main{8, 52, w - 16, h - 52 - 28};
    if (scans_.empty()) {
        paintStart(main);
    } else {
        splitX_ = std::clamp(main.x + main.w * set_.split, main.x + 260, std::max(main.x + 261, main.right() - 320));
        const float drives = std::min(26.0f + static_cast<float>(drives_.size()) * 34.0f + 8, main.h * 0.3f);
        paintTree({main.x, main.y, splitX_ - main.x - 3, main.h - drives - 6});
        paintDrives({main.x, main.bottom() - drives, splitX_ - main.x - 3, drives});
        hot({splitX_ - 4, main.y, 8, main.h}, idSplitter);
        const R right{splitX_ + 3, main.y, main.right() - splitX_ - 3, main.h};
        g.round(right, 8, t_->panel);
        g.outline(right, 8, t_->border);
        paintHeader({right.x, right.y, right.w, 78});
        paintTabs({right.x, right.y + 78, right.w, 38});
        paintView({right.x + 1, right.y + 117, right.w - 2, right.h - 118});
    }
    paintStatus({0, h - 28, w, 28});
    paintToast(w, h);
    paintTip(w, h);
    g_ = nullptr;
}

// ---- Start page --------------------------------------------------------------------------------

void App::paintStart(R a) {
    Gfx& g = *g_;
    const float w = std::min(a.w - 40, 760.0f), x = a.x + (a.w - w) / 2;
    const int perRow = w > 560 ? 2 : 1;
    const float cardW = (w - 14 * static_cast<float>(perRow - 1)) / static_cast<float>(perRow), cardH = 92;
    const int rows = (static_cast<int>(drives_.size()) + perRow - 1) / perRow;
    const float all = 92 + static_cast<float>(rows) * (cardH + 14) + 60;
    float y = a.y + std::max(16.0f, (a.h - all) * 0.4f);
    g.text(L"What is taking up your space?", {x, y, w, 36}, t_->text, Font::Big);
    g.text(L"Pick a drive to scan, choose a folder, or drop one onto this window.", {x, y + 38, w, 22}, t_->muted);
    y += 84;
    for (size_t i = 0; i < drives_.size(); ++i) {
        const VolumeInfo& v = drives_[i];
        const R c{x + static_cast<float>(static_cast<int>(i) % perRow) * (cardW + 14),
                  y + static_cast<float>(static_cast<int>(i) / perRow) * (cardH + 14), cardW, cardH};
        const bool h = isHot(idCard, static_cast<int>(i));
        g.round(c, 10, h ? t_->hover : t_->raised);
        g.outline(c, 10, h ? t_->accent : t_->border);
        g.shellIcon(L"drive:" + v.root, {c.x + 16, c.y + 18, 32, 32});
        const std::wstring name = (v.label.empty() ? std::wstring(L"Local disk") : v.label) + L" (" + v.root.substr(0, 2) + L")";
        g.text(name, {c.x + 62, c.y + 14, c.w - 78, 20}, t_->text, Font::Semi);
        g.text(formatSize(v.free) + L" free of " + formatSize(v.total), {c.x + 62, c.y + 34, c.w - 78, 18}, t_->muted, Font::Small);
        const double used = ratio(v.total - v.free, v.total);
        g.round({c.x + 16, c.y + 66, c.w - 32, 8}, 4, t_->dark ? 0xFF303940 : 0xFFE1E9E5);
        bar({c.x + 16, c.y + 66, c.w - 32, 8}, used, used > 0.92 ? t_->danger : t_->accent);
        hot(c, idCard, static_cast<int>(i));
    }
    y += static_cast<float>(rows) * (cardH + 14) + 6;
    button({x, y, 150, 34}, idPick, glyph::Folder, L"Choose folder…", true);
    button({x + 160, y, 176, 34}, idOpenSaved, glyph::Open, L"Open a saved scan…");
}

// ---- Toolbar -----------------------------------------------------------------------------------

void App::paintToolbar(R r) {
    Gfx& g = *g_;
    const float y = r.y + 9, h = 34;
    float x = 8;
    button({x, y, 92, h}, idScan, glyph::Add, L"Scan", true, false, L"Scan a drive or folder (Ctrl+O)", true);
    x += 100;
    Entry* e = current();
    const bool running = e && e->scan->running();
    const bool narrow = r.w < 1080;
    if (!scans_.empty()) {
        const float bw = narrow ? 34.0f : 92.0f;
        button({x, y, bw, h}, idStopRefresh, running ? glyph::Stop : glyph::Refresh, narrow ? L"" : running ? L"Stop" : L"Refresh", false, false,
               running ? L"Stop scanning (Esc)" : L"Scan again (F5)");
        x += bw + 10;
        static const wchar_t* names[] = {L"Size", L"On disk", L"Files"};
        static const wchar_t* tips[] = {L"Compare by file size", L"Compare by space really used on disk", L"Compare by number of files"};
        const float widths[] = {48, 64, 50};
        const R seg{x, y, 166, h};
        g.round(seg, 7, t_->raised);
        g.outline(seg, 7, t_->border);
        float sx = x + 2;
        for (int i = 0; i < 3; ++i) {
            const R b{sx, y + 3, widths[i] - 1, h - 6};
            const bool on = static_cast<int>(set_.metric) == i;
            if (on) g.round(b, 5, t_->selection);
            else if (isHot(idMetric, i)) g.round(b, 5, t_->hover);
            g.text(names[i], b, on ? t_->text : t_->muted, on ? Font::Semi : Font::Body, Align::Center);
            hot(b, idMetric, i, tips[i]);
            sx += widths[i];
        }
        x += 174;
        static const wchar_t* units[] = {L"Auto", L"Bytes", L"KB", L"MB", L"GB", L"TB"};
        button({x, y, 72, h}, idUnit, 0, units[static_cast<int>(set_.unit)], false, false, L"Unit for sizes", true);
        x += 76;
        const float ew = narrow ? 54.0f : 100.0f;
        button({x, y, ew, h}, idExpand, glyph::Levels, narrow ? L"" : L"Expand", false, false, L"Open the tree to a level", true);
        x += ew + 8;
    }
    float right = r.right() - 8;
    auto iconButton = [&](int id, wchar_t icon, std::wstring tip) {
        right -= 34;
        button({right, y, 34, h}, id, icon, L"", false, false, std::move(tip));
        right -= 2;
    };
    iconButton(idMore, glyph::More, L"More");
    iconButton(idTheme, t_->dark ? glyph::Sun : glyph::Moon, t_->dark ? L"Light theme" : L"Dark theme");
    if (!scans_.empty()) iconButton(idExport, glyph::Export, L"Export (Ctrl+E)");
    if (!elevated_) iconButton(idTurbo, glyph::Shield, L"Turbo: restart as administrator to read the NTFS file table directly");
    if (!scans_.empty() && right - x > 130) {
        const float sw = std::min(300.0f, right - x - 6);
        const R box{right - sw - 4, y, sw, h};
        const bool focus = GetFocus() == edit_;
        g.round(box, 7, t_->raised);
        g.outline(box, 7, focus ? t_->accent : t_->border);
        g.icon(glyph::Search, {box.x + 6, box.y, 24, box.h}, t_->muted);
        editRect_ = {box.x + 32, box.y + 8, box.w - 60, box.h - 15};
        const bool has = GetWindowTextLengthW(edit_) > 0;
        if (&g != window_.get()) {  // pictures do not include the real text box, so draw what it holds
            wchar_t buf[200] = L"";
            GetWindowTextW(edit_, buf, 200);
            g.text(has ? buf : L"Search files and folders", {box.x + 34, box.y, box.w - 62, box.h}, has ? t_->text : t_->muted);
        }
        hot(box, idSearch);
        if (has) {
            const R c{box.right() - 28, box.y + 5, 24, 24};
            if (isHot(idClearSearch)) g.round(c, 5, t_->hover);
            g.icon(glyph::Close, c, t_->muted, Font::IconSmall);
            hot(c, idClearSearch, 0, L"Clear");
        }
    }
}

// ---- Tree --------------------------------------------------------------------------------------

void App::paintTree(R r) {
    Gfx& g = *g_;
    g.round(r, 8, t_->panel);
    g.outline(r, 8, t_->border);

    struct Col {
        int id;
        const wchar_t* title;
        float w;
    };
    // Widest set that still leaves a comfortable name column; drag the divider to see more.
    const bool byAlloc = set_.metric == Metric::Alloc, byFiles = set_.metric == Metric::Files;
    std::vector<Col> wish;
    if (byFiles) wish = {{tcFiles, L"Files", 70}, {tcSize, L"Size", 80}};
    else if (byAlloc) wish = {{tcAlloc, L"On disk", 80}, {tcSize, L"Size", 80}};
    else wish = {{tcSize, L"Size", 80}};
    if (compare_) wish.push_back({tcChange, L"Change", 84});
    wish.push_back({tcPercent, L"%", 56});
    if (!byFiles) wish.push_back({tcFiles, L"Files", 70});
    if (!byAlloc) wish.push_back({tcAlloc, L"On disk", 80});
    wish.push_back({tcModified, L"Modified", 122});
    wish.push_back({tcDirs, L"Folders", 64});
    std::vector<Col> cols;
    float left = r.w - 14 - 190;
    for (const Col& c : wish) {
        if (c.w > left) break;
        cols.push_back(c);
        left -= c.w;
    }
    float colsW = 0;
    for (auto& c : cols) colsW += c.w;
    const float nameW = r.w - 14 - colsW;

    auto head = [&](R h, int id, const wchar_t* title, bool rightAlign) {
        if (isHot(idTreeHead, id)) g.round(h.inset(2, 3), 5, t_->hover);
        const bool on = treeSort_ == id;
        R tr = h.inset(8, 0);
        if (on) {
            const R ic = rightAlign ? R{h.right() - 24 - g.width(title, Font::Small), h.y, 14, h.h} : R{h.x + 8 + g.width(title, Font::Small) + 4, h.y, 14, h.h};
            g.icon(treeDesc_ ? glyph::Down : glyph::SortUp, ic, t_->accent, Font::IconSmall);
        }
        g.text(title, tr, on ? t_->text : t_->muted, Font::Small, rightAlign ? Align::Right : Align::Left);
        hot(h, idTreeHead, id);
    };
    head({r.x + 4, r.y + 2, nameW, kHeadH - 2}, tcName, L"Name", false);
    float x = r.x + 4 + nameW;
    for (auto& c : cols) {
        head({x, r.y + 2, c.w, kHeadH - 2}, c.id, c.title, true);
        x += c.w;
    }
    g.fill({r.x + 1, r.y + kHeadH, r.w - 2, 1}, t_->border);

    const R body{r.x + 1, r.y + kHeadH + 1, r.w - 2, r.h - kHeadH - 5};
    treeBody_ = body;
    treeScroll_.view = body.h;
    const float y0 = body.y - treeScroll_.pos;
    const int first = std::max(0, static_cast<int>(treeScroll_.pos / kRowH));
    const int last = std::min(static_cast<int>(rows_.size()), first + static_cast<int>(body.h / kRowH) + 2);
    g.clip(body);
    for (int i = first; i < last; ++i) {
        const TreeRow& row = rows_[i];
        Entry* e = entry(row.ref.scan);
        if (!e) continue;
        const Store& s = e->scan->store();
        const u32 n = row.ref.node;
        const R line{body.x + 3, y0 + static_cast<float>(i) * kRowH, body.w - 13, kRowH};
        const bool picked = !row.group && row.ref == sel_;
        if (picked) g.round(line.inset(0, 1), 5, treeFocus_ ? t_->selection : mix(t_->selection, t_->panel, 0.45f));
        else if (hover_.id == idTreeRow && hover_.arg == i) g.round(line.inset(0, 1), 5, t_->hover);
        hot(line, idTreeRow, i);

        const bool dir = s.isDir(n);
        const u32 parent = row.group ? n : s.node(n).parent;
        const Metric m = set_.metric;
        const u64 value = m == Metric::Size ? row.size : m == Metric::Alloc ? row.alloc : row.files;
        const double share = parent == kNone ? 1.0 : ratio(value, metricOf(s, parent, m));

        const float indent = std::min(static_cast<float>(row.depth) * 16.0f, nameW * 0.55f);
        float cx = line.x + 2 + indent;
        const float nameEnd = r.x + 4 + nameW - 6;
        if (!row.hidden) bar({cx + 18, line.y + 3, nameEnd - cx - 18, kRowH - 6}, share, withAlpha(t_->bar, t_->dark ? (picked ? 0.62f : 0.42f) : (picked ? 0.75f : 0.50f)));
        if (row.canOpen) {
            const R c{cx, line.y, 18, kRowH};
            g.icon(row.open ? glyph::Down : glyph::Right, c, isHot(idTreeChevron, i) ? t_->text : t_->muted, Font::IconSmall);
            hot(c, idTreeChevron, i);
        }
        cx += 20;
        if (row.group) g.icon(glyph::Copies, {cx, line.y, 18, kRowH}, t_->muted, Font::Icon);
        else g.shellIcon(fileIconKey(s, n), {cx + 1, line.y + 5, 16, 16});
        cx += 24;
        std::wstring name = row.group ? formatCount(row.files) + (row.hidden ? L" more files not listed" : row.files == 1 ? L" file" : L" files") : std::wstring(s.name(n));
        if (n == 0 && !row.group && e->saved) name += L"  (saved " + formatDate(e->scan->finishedAt, false) + L")";
        const u16 fl = s.flags(n);
        if (!row.group && (fl & kDenied)) name += L"  – no access";
        else if (!row.group && (fl & kLink)) name += L"  – link";
        const bool strong = share >= 0.5 && dir && !row.group;
        g.text(name, {cx, line.y, nameEnd - cx, kRowH}, row.group || (fl & (kDenied | kLink)) ? t_->muted : t_->text, strong ? Font::Semi : Font::Body);

        x = r.x + 4 + nameW;
        for (auto& c : cols) {
            if (row.hidden) break;
            std::wstring v;
            Color ink = c.id == treeSort_ ? t_->text : t_->muted;
            switch (c.id) {
                case tcSize: v = formatSize(row.size, set_.unit); break;
                case tcAlloc: v = formatSize(row.alloc, set_.unit); break;
                case tcPercent: v = formatPercent(share); break;
                case tcFiles: v = dir ? formatCount(row.files) : L""; break;
                case tcDirs: v = dir && !row.group ? formatCount(s.dirs(n)) : L""; break;
                case tcModified: v = row.group ? L"" : formatDate(s.mtime(n)); break;
                case tcChange:
                    if (compare_ && compareScan_ == e->id && !row.group) {
                        const i64 d = compare_->delta(n, m);
                        if (compare_->match(n) == kNone) v = L"new", ink = t_->danger;
                        else if (d == 0) v = L"–";
                        else {
                            v = m == Metric::Files ? (d > 0 ? L"+" : L"−") + formatCount(static_cast<u64>(d > 0 ? d : -d)) : formatDelta(d, set_.unit);
                            ink = d > 0 ? t_->danger : t_->good;
                        }
                    }
                    break;
                default: break;
            }
            g.text(v, {x + 2, line.y, c.w - 8, kRowH}, ink, Font::Body, Align::Right);
            x += c.w;
        }
    }
    g.unclip();
    treeTrack_ = {body.right() - 11, body.y + 2, 11, body.h - 2};
    scrollbar(treeTrack_, treeScroll_, idTreeBar);
}

void App::paintDrives(R r) {
    Gfx& g = *g_;
    g.round(r, 8, t_->panel);
    g.outline(r, 8, t_->border);
    g.text(L"Drives", {r.x + 12, r.y + 4, 200, 20}, t_->muted, Font::Small);
    g.clip(r.inset(1, 1));
    float y = r.y + 26;
    for (size_t i = 0; i < drives_.size(); ++i, y += 34) {
        const VolumeInfo& v = drives_[i];
        const R line{r.x + 4, y, r.w - 8, 32};
        if (isHot(idDrive, static_cast<int>(i))) g.round(line, 5, t_->hover);
        g.shellIcon(L"drive:" + v.root, {line.x + 8, y + 8, 16, 16});
        const float nw = std::min(150.0f, r.w * 0.32f);
        g.text((v.label.empty() ? L"Local disk" : v.label) + L" (" + v.root.substr(0, 2) + L")", {line.x + 32, y, nw - 4, 32}, t_->text);
        const std::wstring free = formatSize(v.free) + L" free of " + formatSize(v.total);
        const float fw = g.width(free, Font::Small) + 14;
        g.text(free, {line.right() - fw, y, fw - 8, 32}, t_->muted, Font::Small, Align::Right);
        const R track{line.x + 36 + nw, y + 12, line.w - nw - fw - 46, 8};
        if (track.w > 30) {
            const double used = ratio(v.total - v.free, v.total);
            g.round(track, 4, t_->dark ? 0xFF303940 : 0xFFE1E9E5);
            bar(track, used, used > 0.92 ? t_->danger : t_->accent);
        }
        hot(line, idDrive, static_cast<int>(i), L"Scan " + v.root + L"  •  " + v.fileSystem + L"  •  " + formatPercent(ratio(v.total - v.free, v.total)) + L" used");
    }
    g.unclip();
}

// ---- Selected folder ---------------------------------------------------------------------------

void App::paintHeader(R r) {
    Gfx& g = *g_;
    const Store* s = store(sel_);
    if (!s) return;
    // Path as clickable parts; the beginning is dropped when it does not fit.
    std::vector<u32> chain;
    for (u32 n = sel_.node; n != kNone; n = s->node(n).parent) chain.push_back(n);
    std::reverse(chain.begin(), chain.end());
    const bool top = sel_.node == 0;
    const R up{r.x + 8, r.y + 8, 28, 28};
    if (!top && isHot(idUp)) g.round(up, 6, t_->hover);
    g.icon(glyph::Up, up, top ? withAlpha(t_->muted, 0.4f) : t_->text);
    if (!top) hot(up, idUp, 0, L"Up one folder (Backspace)");
    const float space = r.w - 56;
    std::vector<float> w;
    float total = 0;
    for (u32 n : chain) {
        w.push_back(g.width(s->name(n), Font::Semi) + 14);
        total += w.back() + 14;
    }
    if (total > space) {
        total = 0;
        for (float& x : w) total += (x = std::min(x, 260.0f)) + 14;
    }
    size_t from = 0;
    while (from + 1 < chain.size() && total > space - (from ? 22 : 0)) total -= w[from++] + 14;
    float x = r.x + 42;
    if (from) {
        g.text(L"…", {x, r.y + 8, 18, 28}, t_->muted);
        x += 20;
    }
    for (size_t i = from; i < chain.size(); ++i) {
        const R c{x, r.y + 9, std::min(w[i], r.right() - x - 8), 26};
        const bool lastPart = i + 1 == chain.size();
        if (isHot(idCrumb, static_cast<int>(chain[i]))) g.round(c, 5, t_->hover);
        g.text(s->name(chain[i]), c.inset(6, 0), lastPart ? t_->text : t_->muted, lastPart ? Font::Semi : Font::Body);
        hot(c, idCrumb, static_cast<int>(chain[i]));
        x += w[i];
        if (!lastPart) {
            g.icon(glyph::Right, {x, r.y + 9, 14, 27}, t_->muted, Font::IconSmall);
            x += 14;
        }
    }

    const u32 n = sel_.node;
    const bool dir = s->isDir(n);
    std::vector<std::pair<const wchar_t*, std::wstring>> stats = {{L"Size", formatSize(s->size(n), set_.unit)}, {L"On disk", formatSize(s->alloc(n), set_.unit)}};
    if (dir) {
        stats.push_back({L"Files", formatCount(s->files(n))});
        stats.push_back({L"Folders", formatCount(s->dirs(n))});
    }
    stats.push_back({L"Last change", formatDate(s->mtime(n))});
    x = r.x + 14;
    for (auto& [label, value] : stats) {
        const float lw = g.width(label, Font::Small) + 6, vw = g.width(value, Font::Semi) + 20;
        if (x + lw + vw > r.right()) break;
        g.text(label, {x, r.y + 44, lw + 2, 22}, t_->muted, Font::Small);
        g.text(value, {x + lw, r.y + 43, vw, 22}, t_->text, Font::Semi);
        x += lw + vw;
    }
}

void App::paintTabs(R r) {
    Gfx& g = *g_;
    static const struct {
        wchar_t icon;
        const wchar_t* name;
    } tabs[kViews] = {{glyph::Map, L"Treemap"}, {glyph::Pie, L"Chart"}, {glyph::List, L"Contents"}, {glyph::Tag, L"Types"}, {glyph::Clock, L"Age"},
                      {glyph::Sort, L"Largest"}, {glyph::People, L"Owners"}, {glyph::History, L"History"}, {glyph::Copies, L"Duplicates"}, {glyph::Search, L"Search"}};
    float full = 0;
    float w[kViews];
    for (int i = 0; i < kViews; ++i) {
        w[i] = g.width(tabs[i].name, Font::Semi) + 40;
        full += w[i];
    }
    const bool compact = full > r.w - 12;
    float x = r.x + 6;
    for (int i = 0; i < kViews; ++i) {
        const bool on = static_cast<int>(view_) == i, label = !compact || on;
        const R t{x, r.y + 2, label ? w[i] : 34, r.h - 6};
        if (isHot(idTab, i) && !on) g.round(t, 6, t_->hover);
        g.icon(tabs[i].icon, {t.x + 8, t.y, 18, t.h}, on ? t_->accent : t_->muted);
        if (label) g.text(tabs[i].name, {t.x + 31, t.y, t.w - 32, t.h}, on ? t_->text : t_->muted, on ? Font::Semi : Font::Body);
        if (on) g.round({t.x + 8, r.bottom() - 3, t.w - 16, 3}, 1.5f, t_->accent);
        hot(t, idTab, i, label ? L"" : tabs[i].name);
        x += t.w;
    }
    g.fill({r.x + 1, r.bottom() - 0.5f, r.w - 2, 1}, t_->border);
}

void App::paintView(R r) {
    Entry* e = current();
    const Store* s = store(sel_);
    if (!e || !s) return;
    if (e->scan->state() == ScanState::Failed) return paintEmpty(r, glyph::Warning, L"This scan did not finish", e->scan->error());
    const u32 dir = folderOf(sel_);
    const bool empty = dir == kNone || s->files(dir) == 0;
    const bool perFolder = view_ != View::History && view_ != View::Search;
    if (perFolder && empty) {
        if (e->scan->running()) return paintProgress(r, e->scan->progress, e->scan->progress >= 0 ? L"Reading the NTFS file table…" : L"Scanning…");
        return paintEmpty(r, glyph::Folder, L"Nothing in here", L"This folder holds no files.");
    }
    switch (view_) {
        case View::Map: return paintMap(r);
        case View::Chart: return paintChart(r);
        case View::Ages: return paintAges(r);
        case View::History: return paintHistory(r);
        case View::Owners:
            if (ownersBusy_) {
                const u64 all = std::max<u64>(1, ownersOf_.node != kNone ? s->files(ownersOf_.node) : 1);
                return paintProgress(r, ratio(*ownersDone_, all), L"Reading who owns each file…");
            }
            if (owners_.empty() || !(ownersOf_ == Ref{e->id, dir})) {
                paintEmpty({r.x, r.y, r.w, r.h - 40}, glyph::People, L"Who owns these files?", L"This reads the owner of every file, so it runs only when you ask.");
                button({r.x + r.w / 2 - 75, r.y + r.h * 0.40f + 34, 150, 34}, idOwnersStart, glyph::People, L"Read owners", true);
                return;
            }
            return paintTable(r);
        case View::Dupes: {
            static const wchar_t* stage[] = {L"Starting…", L"Grouping files by size…", L"Comparing the start of each file…", L"Comparing complete files…"};
            if (dupesBusy_) {
                const u64 total = dupProgress_->bytesTotal;
                std::wstring label = stage[std::clamp(dupProgress_->stage.load(), 0, 3)];
                if (total) label += L"  " + formatSize(dupProgress_->bytesDone) + L" of " + formatSize(total);
                return paintProgress(r, dupProgress_->stage < 2 ? -1 : ratio(dupProgress_->bytesDone, total), label);
            }
            const bool done = dupesOf_ == Ref{e->id, dir};
            const R bar1{r.x, r.y, r.w, 44};
            float x = r.x + 10;
            button({x, r.y + 6, 136, 32}, idDupStart, glyph::Search, done ? L"Search again" : L"Find duplicates", !done);
            x += 144;
            button({x, r.y + 6, 148, 32}, idDupMin, 0, L"Larger than " + formatSize(set_.dupMin), false, false, L"Ignore smaller files", true);
            x += 152;
            if (done && !lines_.empty() && r.right() - x > 90) button({x, r.y + 6, 84, 32}, idDupSelect, 0, L"Select", false, false, L"Select extra copies", true);
            if (!picked_.empty()) {
                u64 sum = 0;
                for (u32 n : pickedNodes()) sum += s->size(n);
                const std::wstring label = L"Delete " + formatCount(pickedNodes().size()) + L" (" + formatSize(sum, set_.unit) + L")";
                const float w = g_->width(label, Font::Semi) + 46;
                if (r.right() - w - 10 > x + 88) button({r.right() - w - 10, r.y + 6, w, 32}, idDeletePicked, glyph::Delete, label, true, false, L"Move to the Recycle Bin");
            }
            const R rest{r.x, bar1.bottom(), r.w, r.h - 44};
            if (!done) return paintEmpty(rest, glyph::Copies, L"Find files you have more than once", L"Files are compared byte for byte. Nothing is deleted unless you choose it.");
            if (lines_.empty()) return paintEmpty(rest, glyph::Check, L"No duplicates found", L"Try a smaller minimum size.");
            return paintTable(rest);
        }
        case View::Search:
            if (!searchError_.empty()) return paintEmpty(r, glyph::Info, L"Check the search", searchError_);
            if (searchText_.empty()) return paintEmpty(r, glyph::Search, L"Search inside this scan", L"Try:  *.mp4      size:>1gb older:1y      ext:zip,rar      /^IMG_\\d+/");
            if (lines_.empty()) {
                if (searchBusy_) return paintProgress(r, -1, L"Searching…");
                return paintEmpty(r, glyph::Search, L"Nothing found", L"No file or folder in the selected folder matches.");
            }
            return paintTable(r);
        default:
            if (lines_.empty() && breakdownBusy_) return paintProgress(r, -1, L"Adding things up…");
            return paintTable(r);
    }
}

void App::paintMap(R r) {
    Gfx& g = *g_;
    const Store* s = store(sel_);
    const float legend = 30;
    const R area{r.x + 8, r.y + 8, r.w - 16, r.h - legend - 12};
    mapRect_ = area;
    const D2D1_RECT_F px = g.rect(area);
    const int pw = static_cast<int>(std::lround((px.right - px.left) * scale_)), ph = static_cast<int>(std::lround((px.bottom - px.top) * scale_));
    ensureMap(pw, ph);
    const bool usable = map_ && mapScan_ == sel_.scan;
    if (usable) {
        if (mapBitmapOf_ != map_.get() || mapBitmapOwner_ != &g) {
            mapBitmap_ = g.bitmap(map_->pixels.data(), map_->width, map_->height);
            mapBitmapOf_ = map_.get();
            mapBitmapOwner_ = &g;
        }
        const bool exact = map_->width == pw && map_->height == ph;
        if (mapBitmap_) g.draw(mapBitmap_.Get(), area, exact);
        const float fx = area.w / static_cast<float>(map_->width), fy = area.h / static_cast<float>(map_->height);
        auto toR = [&](const TreemapItem& i) { return R{area.x + i.x * fx, area.y + i.y * fy, i.w * fx, i.h * fy}; };
        g.clip(area);
        for (const TreemapItem& i : map_->items) {
            const R q = toR(i);
            if (i.header) {
                const bool wide = q.w > 130;
                const std::wstring size = wide ? metricText(i.value) : L"";
                const float sw = wide ? g.width(size, Font::Small) + 10 : 4;
                g.text(s->name(i.node), {q.x + 6, q.y, q.w - sw - 8, 18}, t_->text, Font::Small);
                if (wide) g.text(size, {q.right() - sw - 2, q.y, sw - 4, 18}, t_->muted, Font::Small, Align::Right);
            } else if (i.tiny) {
                if (q.w > 90 && q.h > 22) {
                    const Color ink = 0xFFFFFFFF;
                    g.text(formatCount(i.tiny) + L" small items", {q.x + 6, q.y + 3, q.w - 10, 16}, ink, Font::Small);
                    if (q.h > 40) g.text(metricText(i.value), {q.x + 6, q.y + 18, q.w - 10, 16}, withAlpha(ink, 0.85f), Font::Small);
                }
            } else if (!i.dir && q.w > 54 && q.h > 19) {
                const Color ink = inkOn(t_->category[static_cast<int>(fileCategory(s->name(i.node)))]);
                g.text(s->name(i.node), {q.x + 5, q.y + 2, q.w - 9, 16}, ink, Font::Small);
                if (q.h > 38 && q.w > 60) g.text(metricText(i.value), {q.x + 5, q.y + 17, q.w - 9, 16}, withAlpha(ink, 0.85f), Font::Small);
            }
        }
        const Color ring = t_->dark ? 0xFFFFFFFF : 0xFF101417;
        if (mapPick_ != kNone)
            if (const TreemapItem* i = map_->find(mapPick_)) g.outline(toR(*i), 2, ring, 2.5f);
        if (hover_.id == idMap && area.has(mx_, my_))
            if (const TreemapItem* i = map_->hit((mx_ - area.x) / fx, (my_ - area.y) / fy)) g.outline(toR(*i), 2, withAlpha(ring, 0.8f), 1.5f);
        g.unclip();
        hot(area, idMap);
    } else {
        paintProgress(area, -1, L"Drawing the map…");
    }

    // Legend, with each kind's total so colour is never the only clue.
    float x = r.x + 12;
    const float y = r.bottom() - legend;
    const bool known = breakdownScan_ == sel_.scan;
    float need = 0;
    for (int i = 0; i < kCategories; ++i)
        if (const u64 v = known ? breakdown_.categories[i].get(set_.metric) : 1)
            need += 38 + g.width(categoryName(static_cast<Category>(i)), Font::Small) + (known ? g.width(metricText(v), Font::Small) : 0);
    const bool values = known && x + need - 16 < r.right() - 4;
    for (int i = 0; i < kCategories; ++i) {
        const u64 v = known ? breakdown_.categories[i].get(set_.metric) : 0;
        if (known && !v) continue;
        const std::wstring name = categoryName(static_cast<Category>(i)), val = values ? metricText(v) : L"";
        const float nw = g.width(name, Font::Small), vw = val.empty() ? 0 : g.width(val, Font::Small) + 6;
        if (x + 16 + nw + vw > r.right() - 4) break;
        g.round({x, y + 9, 11, 11}, 3, t_->category[i]);
        g.text(name, {x + 16, y + 4, nw + 4, 20}, t_->text, Font::Small);
        if (vw > 0) g.text(val, {x + 16 + nw + 5, y + 4, vw + 4, 20}, t_->muted, Font::Small);
        x += 16 + nw + vw + 16;
    }
}

void App::paintChart(R r) {
    Gfx& g = *g_;
    rebuildChart();
    std::vector<ChartPart> parts = chart_;
    u64 rest = chartRest_;
    const u64 total = chartTotal_;
    size_t restCount = chartRestCount_;

    static const wchar_t* modes[] = {L"Donut", L"Bars"};
    for (int i = 0; i < 2; ++i) {
        const R b{r.x + 12 + static_cast<float>(i) * 68, r.y + 10, 64, 28};
        const bool on = set_.donut == (i == 0);
        if (on) g.round(b, 6, t_->selection);
        else if (isHot(idChartMode, i)) g.round(b, 6, t_->hover);
        g.text(modes[i], b, on ? t_->text : t_->muted, on ? Font::Semi : Font::Body, Align::Center);
        hot(b, idChartMode, i);
    }
    const R area{r.x + 14, r.y + 48, r.w - 28, r.h - 56};
    if (parts.empty()) return;

    if (set_.donut) {
        // Seven slices keep their own colour; the rest is one neutral slice.
        while (parts.size() > 8 || (restCount && parts.size() > 7)) {
            rest += parts.back().value;
            ++restCount;
            parts.pop_back();
        }
        if (restCount) parts.push_back({kNone, formatCount(restCount) + L" more", rest});
        const bool wide = area.w > 470;
        const float size = std::min(wide ? area.w * 0.46f : area.w, wide ? area.h : area.h * 0.55f);
        const float rad = std::max(40.0f, size / 2 - 6), cx = area.x + size / 2, cy = wide ? area.y + std::min(area.h, size + 40) / 2 : area.y + size / 2;
        const float inner = rad * 0.62f, pad = parts.size() > 1 ? 2.0f / rad : 0;
        float at = 0;
        int over = hover_.id == idChartItem ? hover_.arg : -1;
        const float dx = mx_ - cx, dy = my_ - cy, dist = std::sqrt(dx * dx + dy * dy);
        if (dist > inner && dist < rad + 4) {
            float a = std::atan2(dx, -dy);
            if (a < 0) a += 6.28318f;
            float b = 0;
            for (size_t i = 0; i < parts.size(); ++i) {
                b += static_cast<float>(ratio(parts[i].value, total)) * 6.28318f;
                if (a <= b) {
                    over = static_cast<int>(i);
                    hot({cx - rad, cy - rad, rad * 2, rad * 2}, idChartItem, over);
                    break;
                }
            }
        }
        for (size_t i = 0; i < parts.size(); ++i) {
            const float sweep = static_cast<float>(ratio(parts[i].value, total)) * 6.28318f;
            const Color c = t_->series[restCount && i + 1 == parts.size() ? 7 : i];
            g.arc(cx, cy, inner, rad + (over == static_cast<int>(i) ? 4 : 0), at + pad / 2, std::max(sweep - pad, 0.004f), over >= 0 && over != static_cast<int>(i) ? withAlpha(c, 0.45f) : c);
            at += sweep;
        }
        g.text(metricText(over >= 0 ? parts[over].value : total), {cx - inner, cy - 20, inner * 2, 26}, t_->text, Font::Title, Align::Center);
        g.text(over >= 0 ? formatPercent(ratio(parts[over].value, total)) : set_.metric == Metric::Files ? L"files" : L"in total", {cx - inner, cy + 5, inner * 2, 18}, t_->muted, Font::Small, Align::Center);
        const float lx = wide ? area.x + size + 24 : area.x, lw = area.right() - lx;
        float y = wide ? cy - static_cast<float>(parts.size()) * 15 : area.y + size + 14;
        for (size_t i = 0; i < parts.size() && y + 30 <= r.bottom(); ++i, y += 30) {
            const R line{lx, y, lw, 28};
            if (over == static_cast<int>(i)) g.round(line, 5, t_->hover);
            g.round({lx + 8, y + 8, 12, 12}, 3, t_->series[restCount && i + 1 == parts.size() ? 7 : i]);
            g.text(parts[i].name, {lx + 28, y, lw - 28 - 150, 28}, t_->text);
            g.text(metricText(parts[i].value), {line.right() - 150, y, 84, 28}, t_->text, Font::Body, Align::Right);
            g.text(formatPercent(ratio(parts[i].value, total)), {line.right() - 64, y, 56, 28}, t_->muted, Font::Body, Align::Right);
            hot(line, idChartItem, static_cast<int>(i));
        }
    } else {
        const float rowH = 30, nameW = std::min(200.0f, area.w * 0.34f);
        const size_t fit = static_cast<size_t>(std::max(1.0f, area.h / rowH));
        const u64 big = parts[0].value;
        for (size_t i = 0; i < parts.size() && i < fit; ++i) {
            const float y = area.y + static_cast<float>(i) * rowH;
            const R line{area.x - 4, y, area.w + 8, rowH};
            if (i + 1 == fit && parts.size() + restCount > fit) {
                for (size_t k = i; k < parts.size(); ++k) rest += parts[k].value;
                g.text(formatCount(parts.size() + restCount - i) + L" more, " + metricText(rest) + L" together", {area.x, y, area.w, rowH}, t_->muted);
                break;
            }
            if (isHot(idChartItem, static_cast<int>(i))) g.round(line, 5, t_->hover);
            g.text(parts[i].name, {area.x, y, nameW - 10, rowH}, t_->text, Font::Body, Align::Right);
            const float maxW = area.w - nameW - 150;
            const float w = std::max(2.0f, maxW * static_cast<float>(ratio(parts[i].value, big)));
            g.round({area.x + nameW, y + 7, w, rowH - 14}, 4, t_->accent);
            g.text(metricText(parts[i].value) + L"   " + formatPercent(ratio(parts[i].value, total)), {area.x + nameW + w + 8, y, 150, rowH}, t_->muted, Font::Small);
            hot(line, idChartItem, static_cast<int>(i));
        }
    }
    chartNodes_.clear();
    for (auto& p : parts) chartNodes_.push_back(p.node);
}

void App::paintAges(R r) {
    Gfx& g = *g_;
    if (breakdownScan_ != sel_.scan) return paintProgress(r, -1, L"Adding things up…");
    const R area{r.x + 18, r.y + 14, r.w - 36, r.h - 20};
    g.text(L"When files were last changed", {area.x, area.y, area.w, 24}, t_->text, Font::Semi);
    u64 big = 1, all = 0;
    for (auto& a : breakdown_.ages) {
        big = std::max(big, a.t.get(set_.metric));
        all += a.t.get(set_.metric);
    }
    const float rowH = std::clamp((area.h - 40) / 9.0f, 24.0f, 42.0f), nameW = 112;
    float y = area.y + 34;
    for (size_t i = 0; i < breakdown_.ages.size() && y + rowH <= r.bottom(); ++i, y += rowH) {
        const AgeRow& a = breakdown_.ages[i];
        const u64 v = a.t.get(set_.metric);
        g.text(a.label, {area.x, y, nameW - 10, rowH}, t_->text, Font::Body, Align::Right);
        const float maxW = std::max(20.0f, area.w - nameW - 220);
        const float w = v ? std::max(2.0f, maxW * static_cast<float>(ratio(v, big))) : 0;
        if (w > 0) g.round({area.x + nameW, y + 5, w, rowH - 10}, 4, t_->accent);
        std::wstring label = metricText(v) + L"   " + formatPercent(ratio(v, all));
        if (set_.metric != Metric::Files) label += L"   " + formatCount(a.t.files) + L" files";
        g.text(label, {area.x + nameW + w + 8, y, 230, rowH}, t_->muted, Font::Small);
    }
}

void App::paintHistory(R r) {
    Gfx& g = *g_;
    if (history_.empty()) return paintEmpty(r, glyph::History, L"No history yet", L"Every finished scan of this folder adds a point here.");
    const R plot{r.x + 86, r.y + 20, r.w - 112, std::min(220.0f, r.h * 0.45f)};
    u64 lo = ~0ull, hi = 0;
    for (auto& p : history_) {
        lo = std::min(lo, p.size);
        hi = std::max(hi, p.size);
    }
    const double pad = std::max(static_cast<double>(hi - lo) * 0.15, static_cast<double>(hi) * 0.01 + 1);
    const double y0 = std::max(0.0, static_cast<double>(lo) - pad), y1 = static_cast<double>(hi) + pad;
    for (int i = 0; i <= 4; ++i) {
        const float y = plot.bottom() - plot.h * static_cast<float>(i) / 4;
        g.fill({plot.x, y, plot.w, 1}, t_->grid);
        g.text(formatSize(static_cast<u64>(y0 + (y1 - y0) * i / 4), set_.unit), {r.x + 4, y - 9, 74, 18}, t_->muted, Font::Small, Align::Right);
    }
    const u32 t0 = history_.front().when, t1 = std::max(history_.back().when, t0 + 1);
    std::vector<D2D1_POINT_2F> pts;
    for (auto& p : history_) {
        const float fx = history_.size() == 1 ? 0.5f : static_cast<float>(static_cast<double>(p.when - t0) / (t1 - t0));
        pts.push_back({plot.x + plot.w * fx, plot.bottom() - plot.h * static_cast<float>((static_cast<double>(p.size) - y0) / (y1 - y0))});
    }
    g.polyline(pts, t_->accent, 2, 0, plot.bottom());  // no fill: the axis does not start at zero
    int closest = -1;
    if (plot.inset(-10, -10).has(mx_, my_)) {
        float best = 1e9f;
        for (size_t i = 0; i < pts.size(); ++i)
            if (std::abs(pts[i].x - mx_) < best) {
                best = std::abs(pts[i].x - mx_);
                closest = static_cast<int>(i);
            }
        if (closest >= 0) g.fill({pts[closest].x, plot.y, 1, plot.h}, withAlpha(t_->muted, 0.6f));
    }
    if (pts.size() <= 60)
        for (size_t i = 0; i < pts.size(); ++i) {
            g.ellipse(pts[i].x, pts[i].y, static_cast<int>(i) == closest ? 7.0f : 5.5f, t_->panel);
            g.ellipse(pts[i].x, pts[i].y, static_cast<int>(i) == closest ? 5.0f : 4.0f, t_->accent);
        }
    hot(plot.inset(-10, -10), idHistoryPlot, closest, closest >= 0 ? formatDate(history_[closest].when) + L"\n" + formatSize(history_[closest].size, set_.unit) + L" in " + formatCount(history_[closest].files) + L" files" : L"");
    g.text(formatDate(t0, false), {plot.x, plot.bottom() + 4, 120, 18}, t_->muted, Font::Small);
    if (history_.size() > 1) g.text(formatDate(history_.back().when, false), {plot.right() - 120, plot.bottom() + 4, 120, 18}, t_->muted, Font::Small, Align::Right);
    paintTable({r.x, plot.bottom() + 30, r.w, r.bottom() - plot.bottom() - 30});
}

void App::paintTable(R r) {
    Gfx& g = *g_;
    const auto cols = columns();
    const Store* s = store(sel_);
    if (cols.empty() || !s || r.h < 60) return;
    const bool checks = view_ == View::Dupes;
    const float lead = checks ? 34.0f : 8.0f;
    float fixed = lead + 14;
    int flex = 0;
    std::vector<float> w;
    // Drop columns from the right end of the fixed set when the pane is narrow.
    for (auto& c : cols) {
        fixed += c.width;
        flex += c.width == 0;
        w.push_back(c.width);
    }
    const float minFlex = 130.0f * static_cast<float>(flex);
    for (size_t i = cols.size(); i-- > 1 && fixed + minFlex > r.w;) {
        if (w[i] == 0) continue;
        fixed -= w[i];
        w[i] = -1;
    }
    const float each = (r.w - fixed) / static_cast<float>(std::max(flex, 1));
    for (auto& v : w)
        if (v == 0) v = each;

    const int v = static_cast<int>(view_);
    const bool sortable = view_ != View::Dupes && view_ != View::History;
    float x = r.x + lead;
    for (size_t c = 0; c < cols.size(); ++c) {
        if (w[c] < 0) continue;
        const R h{x, r.y + 1, w[c], kHeadH - 2};
        const bool on = sortable && sort_[v] == static_cast<int>(c);
        if (sortable && isHot(idTableHead, static_cast<int>(c))) g.round(h.inset(2, 2), 5, t_->hover);
        if (on) {
            const R ic = cols[c].right ? R{h.right() - 24 - g.width(cols[c].title, Font::Small), h.y, 14, h.h} : R{h.x + 8 + g.width(cols[c].title, Font::Small) + 4, h.y, 14, h.h};
            g.icon(desc_[v] ? glyph::Down : glyph::SortUp, ic, t_->accent, Font::IconSmall);
        }
        g.text(cols[c].title, h.inset(8, 0), on ? t_->text : t_->muted, Font::Small, cols[c].right ? Align::Right : Align::Left);
        if (sortable) hot(h, idTableHead, static_cast<int>(c));
        x += w[c];
    }
    g.fill({r.x, r.y + kHeadH, r.w, 1}, t_->border);

    const R body{r.x, r.y + kHeadH + 1, r.w, r.h - kHeadH - 3};
    tableBody_ = body;
    tableScroll_.view = body.h;
    const int first = std::max(0, static_cast<int>(tableScroll_.pos / kRowH));
    const int last = std::min(static_cast<int>(lines_.size()), first + static_cast<int>(body.h / kRowH) + 2);
    g.clip(body);
    for (int i = first; i < last; ++i) {
        const Line& l = lines_[i];
        const R line{body.x + 4, body.y - tableScroll_.pos + static_cast<float>(i) * kRowH, body.w - 14, kRowH};
        if (l.header) {
            g.fill({body.x, line.y + 1, body.w, kRowH - 1}, t_->dark ? 0xFF20272C : 0xFFEFF4F1);
            g.text(cell(l, 0), {line.x + 8, line.y, line.w - 16, kRowH}, t_->text, Font::Semi);
            continue;
        }
        const bool on = picked_.count(i) != 0;
        if (on) g.round(line.inset(0, 1), 5, treeFocus_ ? mix(t_->selection, t_->panel, 0.35f) : t_->selection);
        else if ((hover_.id == idTableRow || hover_.id == idTableCheck) && hover_.arg == i) g.round(line.inset(0, 1), 5, t_->hover);
        if (i == focusLine_ && !treeFocus_) g.outline(line.inset(0, 1), 5, withAlpha(t_->accent, 0.8f));
        hot(line, idTableRow, i);
        if (checks) {
            const R box{line.x + 8, line.y + 5, 16, 16};
            if (on) {
                g.round(box, 4, t_->accent);
                g.icon(glyph::Check, box, t_->accentText, Font::IconSmall);
            } else {
                g.outline(box, 4, t_->muted);
            }
            hot({line.x, line.y, 30, kRowH}, idTableCheck, i);
        }
        x = r.x + lead;
        for (size_t c = 0; c < cols.size(); ++c) {
            if (w[c] < 0) continue;
            const std::wstring text = cell(l, static_cast<int>(c));
            R q{x + 8, line.y, w[c] - 16, kRowH};
            const std::wstring_view title = cols[c].title;
            Color ink = c == 0 ? t_->text : t_->muted;
            if (sortable && sort_[v] == static_cast<int>(c)) ink = t_->text;
            if (c == 0) {
                if (l.node != kNone) {
                    g.shellIcon(fileIconKey(*s, l.node), {q.x, line.y + 5, 16, 16});
                    q.x += 23;
                    q.w -= 23;
                } else if (view_ == View::Types) {
                    g.shellIcon(L"file:" + breakdown_.types[l.index].ext, {q.x, line.y + 5, 16, 16});
                    q.x += 23;
                    q.w -= 23;
                }
            }
            if (title == L"Kind") {
                g.round({q.x, line.y + 8, 10, 10}, 3, t_->category[static_cast<int>(breakdown_.types[l.index].category)]);
                q.x += 16;
                q.w -= 16;
            }
            if (title == L"Share" || title == L"% of folder") {
                const double f = wcstod(text.c_str(), nullptr) / 100.0;
                bar({x + 8, line.y + 6, w[c] - 70, kRowH - 12}, f, withAlpha(t_->bar, t_->dark ? 0.75f : 0.9f));
            }
            if (title == L"Change" && !text.empty()) {
                if (text[0] == L'+' || text == L"new") ink = t_->danger;
                else if (text[0] == L'−') ink = t_->good;
            }
            g.text(text, q, ink, Font::Body, cols[c].right ? Align::Right : Align::Left);
            x += w[c];
        }
    }
    g.unclip();
    tableTrack_ = {body.right() - 11, body.y + 2, 11, body.h - 2};
    scrollbar(tableTrack_, tableScroll_, idTableBar);
}

// ---- Bottom line and overlays ------------------------------------------------------------------

void App::paintStatus(R r) {
    Gfx& g = *g_;
    Entry* e = current();
    if (!e) {
        g.text(elevated_ ? L"Running as administrator: NTFS drives are read in turbo mode." : L"Ready", r.inset(14, 0), t_->muted, Font::Small);
        return;
    }
    const Scan& c = *e->scan;
    const Store& s = c.store();
    std::wstring left;
    if (c.running()) {
        left = L"Scanning…  " + formatCount(s.files(0)) + L" files  •  " + formatSize(s.size(0)) + L"  •  " + formatDuration(c.seconds());
        if (c.progress < 0) left += L"  •  " + c.currentPath();
        const double f = c.progress >= 0 ? c.progress.load()
                         : c.root().size() == 3 && c.volume.total ? ratio(s.alloc(0), c.volume.total - c.volume.free) * 0.98 : 0.0;
        if (f > 0) g.fill({0, r.y, r.w * static_cast<float>(f), 2}, t_->accent);
    } else {
        left = formatCount(s.files(0)) + L" files  •  " + formatCount(s.dirs(0)) + L" folders";
        if (e->saved) left += L"  •  saved scan from " + formatDate(c.finishedAt);
        else left += L"  •  scanned in " + formatDuration(c.seconds()) + L" (" + c.method + L")";
        if (c.state() == ScanState::Cancelled) left += L"  •  stopped early, totals are incomplete";
        if (c.denied) left += L"  •  " + formatCount(c.denied) + L" folders without access";
        if (c.excluded) left += L"  •  " + formatCount(c.excluded) + L" excluded";
    }
    std::wstring right;
    if (c.volume.total) right = c.volume.root + L"  " + formatSize(c.volume.free) + L" free of " + formatSize(c.volume.total);
    const float rw = g.width(right, Font::Small) + 8;
    float end = r.right() - 14;
    g.text(right, {end - rw, r.y, rw, r.h}, t_->muted, Font::Small, Align::Right);
    end -= rw + 10;
    if (compare_ && compareScan_ == e->id) {
        const std::wstring label = L"Compared with " + formatDate(compare_->before().finishedAt) + L"  ×";
        const float w = g.width(label, Font::Small) + 18;
        const R b{end - w, r.y + 4, w, 20};
        g.round(b, 5, isHot(idStopCompare) ? t_->hover : t_->selection);
        g.text(label, b, t_->text, Font::Small, Align::Center);
        hot(b, idStopCompare, 0, L"Stop comparing");
        end -= w + 10;
    }
    g.text(left, {r.x + 14, r.y, end - r.x - 14, r.h}, t_->muted, Font::Small);
}

void App::paintToast(float w, float h) {
    if (toast_.empty()) return;
    if (GetTickCount64() > toastUntil_) {
        toast_.clear();
        return;
    }
    Gfx& g = *g_;
    const float tw = std::min(w - 40, g.width(toast_, Font::Body) + 84);
    const R r{(w - tw) / 2, h - 84, tw, 40};
    g.round(r, 9, t_->dark ? 0xFF303940 : 0xFF20302A);
    g.icon(toastError_ ? glyph::Warning : glyph::Check, {r.x + 12, r.y, 22, r.h}, toastError_ ? 0xFFFF9C8F : 0xFF62D9A6);
    g.text(toast_, {r.x + 42, r.y, r.w - 80, r.h}, 0xFFF3F7F5);
    g.icon(glyph::Close, {r.right() - 32, r.y, 22, r.h}, 0xFFB6C3BE, Font::IconSmall);
    hot(r, idToastClose);
}

void App::paintTip(float w, float h) {
    if (drag_) return;
    Gfx& g = *g_;
    std::wstring text = hover_.tip;
    u32 barColor = 0;
    if (hover_.id == idMap && map_ && mapRect_.has(mx_, my_)) {
        const Store* s = store({mapScan_, 0});
        const TreemapItem* i = s ? map_->hit((mx_ - mapRect_.x) * static_cast<float>(map_->width) / mapRect_.w,
                                             (my_ - mapRect_.y) * static_cast<float>(map_->height) / mapRect_.h) : nullptr;
        if (!i) return;
        if (i->tiny) text = formatCount(i->tiny) + L" small items\n" + metricText(i->value) + L" together, too small to draw one by one";
        else text = std::wstring(s->name(i->node)) + L"\n" + formatSize(s->size(i->node), set_.unit) + L"  •  " +
               formatPercent(ratio(i->value, metricOf(*s, map_->root, mapMetric_))) + L" of this folder";
        if (i->tiny) text += L"\n" + s->path(i->node);
        else if (i->dir) text += L"\n" + formatCount(s->files(i->node)) + L" files";
        else barColor = t_->category[static_cast<int>(fileCategory(s->name(i->node)))];
        if (!i->tiny) text += L"\n" + s->path(s->node(i->node).parent);
    } else if (text.empty() || (hover_.id != idHistoryPlot && GetTickCount64() - hoverSince_ < 450)) {
        if (!text.empty()) SetTimer(hwnd_, 3, 480, nullptr);
        return;
    }
    const auto lines = splitList(text, L'\n');
    float tw = 0;
    for (size_t i = 0; i < lines.size(); ++i) tw = std::max(tw, g.width(lines[i], i ? Font::Small : Font::Semi));
    tw = std::min(tw + 24 + (barColor ? 6 : 0), std::min(460.0f, w - 16));
    const float th = static_cast<float>(lines.size()) * 18 + 12;
    float x = mx_ + 16, y = my_ + 20;
    if (x + tw > w - 6) x = std::max(6.0f, mx_ - tw - 10);
    if (y + th > h - 6) y = std::max(6.0f, my_ - th - 10);
    const R r{x, y, tw, th};
    g.round(r, 7, t_->dark ? 0xF5303940 : 0xFAFFFFFF);
    g.outline(r, 7, t_->dark ? 0xFF46525A : 0xFFC4D0CA);
    if (barColor) g.round({x + 6, y + 8, 4, th - 16}, 2, barColor);
    for (size_t i = 0; i < lines.size(); ++i)
        g.text(lines[i], {x + 12 + (barColor ? 4 : 0), y + 6 + static_cast<float>(i) * 18, tw - 20, 18}, i ? t_->muted : t_->text, i ? Font::Small : Font::Semi);
}

}  // namespace ui
