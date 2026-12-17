// What the window shows: tree rows, table rows, and the background jobs that fill them.
#include "app.h"

#include <thread>

namespace ui {

static u64 openKey(int scan, u32 node, bool group) {
    return (static_cast<u64>(scan) << 34) | (static_cast<u64>(node) << 1) | (group ? 1 : 0);
}

void Scroller::show(float top, float height) {
    if (top < target) target = top;
    else if (top + height > target + view) target = top + height - view;
    target = std::clamp(target, 0.0f, limit());
}

Entry* App::entry(int id) {
    for (auto& e : scans_)
        if (e.id == id) return &e;
    return nullptr;
}

const Store* App::store(Ref r) {
    Entry* e = entry(r.scan);
    return e ? &e->scan->store() : nullptr;
}

u32 App::folderOf(Ref r) {
    const Store* s = store(r);
    if (!s || r.node == kNone) return kNone;
    return s->isDir(r.node) ? r.node : s->node(r.node).parent;
}

std::wstring App::pathOf(Ref r) {
    const Store* s = store(r);
    return s && r.node != kNone ? s->path(r.node) : L"";
}

void App::launch(int kind, std::function<std::function<void()>(const Cancel&)> work) {
    auto gen = jobs_[kind];
    const u64 mine = ++*gen;
    auto running = jobsRunning_;
    ++*running;
    HWND h = hwnd_;
    std::thread([=, work = std::move(work)]() mutable {
        const Cancel cancel = [gen, mine] { return gen->load(std::memory_order_relaxed) != mine; };
        std::function<void()> apply;
        try {
            apply = work(cancel);
        } catch (const std::bad_alloc&) {
        }
        work = nullptr;
        if (apply && !cancel()) {
            auto* call = new std::function<void()>([gen, mine, apply = std::move(apply)] {
                if (gen->load() == mine) apply();
            });
            if (!PostMessageW(h, WM_APP_CALL, 0, reinterpret_cast<LPARAM>(call))) delete call;
        }
        --*running;
    }).detach();
}

void App::toast(std::wstring text, bool error) {
    toast_ = std::move(text);
    toastError_ = error;
    toastUntil_ = GetTickCount64() + (error ? 9000 : 4500);
    redraw();
}

// ---- Tree --------------------------------------------------------------------------------------

void App::rebuildTree() {
    rows_.clear();
    for (auto& e : scans_) addRows(e, 0, 0);
    treeScroll_.content = static_cast<float>(rows_.size()) * kRowH;
    treeScroll_.target = std::clamp(treeScroll_.target, 0.0f, treeScroll_.limit());
    treeScroll_.pos = std::clamp(treeScroll_.pos, 0.0f, treeScroll_.limit());
}

void App::addRows(Entry& e, u32 node, int depth) {
    const Store& s = e.scan->store();
    TreeRow row;
    row.ref = {e.id, node};
    row.depth = depth;
    row.size = s.size(node);
    row.alloc = s.alloc(node);
    const bool dir = s.isDir(node);
    row.files = dir ? s.files(node) : 1;
    row.canOpen = dir && s.childCount(node) > 0;
    row.open = row.canOpen && open_.count(openKey(e.id, node, false));
    rows_.push_back(row);
    if (!row.open) return;

    struct Item {
        u32 node;  // kNone = the group of loose files
        u64 key;
        u64 size, alloc;
    };
    std::vector<Item> dirs;
    std::vector<u32> files;
    u64 fs = 0, fa = 0;
    u32 newest = 0;
    Comparison* cmp = compare_ && compareScan_ == e.id ? compare_.get() : nullptr;
    auto sortKey = [&](u32 i) -> u64 {
        switch (treeSort_) {
            case tcAlloc: return s.alloc(i);
            case tcPercent: return metricOf(s, i, set_.metric);
            case tcFiles: return s.isDir(i) ? s.files(i) : 1;
            case tcDirs: return s.dirs(i);
            case tcModified: return s.mtime(i);
            case tcChange: return cmp ? static_cast<u64>(cmp->delta(i, set_.metric)) ^ (1ull << 63) : s.size(i);
            default: return s.size(i);
        }
    };
    s.forChildren(node, [&](u32 i) {
        if (s.isDir(i)) {
            dirs.push_back({i, sortKey(i), 0, 0});
        } else {
            files.push_back(i);
            fs += s.size(i);
            fa += s.alloc(i);
            newest = std::max(newest, s.mtime(i));
        }
    });
    auto less = [&](u32 a, u64 ka, u32 b, u64 kb) {
        if (treeSort_ != tcName && ka != kb) return treeDesc_ ? ka > kb : ka < kb;
        const int c = compareNoCase(s.name(a), s.name(b));
        return treeSort_ == tcName && treeDesc_ ? c > 0 : c < 0;
    };
    auto sortedFiles = [&] {
        std::vector<std::pair<u64, u32>> f;
        f.reserve(files.size());
        for (u32 i : files) f.push_back({sortKey(i), i});
        const auto order = [&](auto& a, auto& b) { return less(a.second, a.first, b.second, b.first); };
        if (f.size() > kMaxRows) {
            std::nth_element(f.begin(), f.begin() + kMaxRows, f.end(), order);
            f.resize(kMaxRows);
        }
        std::sort(f.begin(), f.end(), order);
        return f;
    };
    auto addFiles = [&](int d) {
        for (auto& [k, i] : sortedFiles()) {
            TreeRow r;
            r.ref = {e.id, i};
            r.depth = d;
            r.size = s.size(i);
            r.alloc = s.alloc(i);
            r.files = 1;
            rows_.push_back(r);
        }
        if (files.size() > kMaxRows) {
            TreeRow r;
            r.ref = {e.id, node};
            r.depth = d;
            r.group = true;
            r.hidden = static_cast<u32>(files.size() - kMaxRows);
            r.files = r.hidden;
            rows_.push_back(r);
        }
    };
    if (dirs.empty()) return addFiles(depth + 1);

    std::sort(dirs.begin(), dirs.end(), [&](const Item& a, const Item& b) { return less(a.node, a.key, b.node, b.key); });
    bool placed = files.empty();
    auto addGroup = [&] {
        placed = true;
        TreeRow r;
        r.ref = {e.id, node};
        r.depth = depth + 1;
        r.group = true;
        r.size = fs;
        r.alloc = fa;
        r.files = static_cast<u32>(files.size());
        r.canOpen = true;
        r.open = open_.count(openKey(e.id, node, true)) != 0;
        rows_.push_back(r);
        if (r.open) addFiles(depth + 2);
    };
    u64 groupKey = fs;
    if (treeSort_ == tcAlloc) groupKey = fa;
    else if (treeSort_ == tcFiles) groupKey = files.size();
    else if (treeSort_ == tcPercent) groupKey = set_.metric == Metric::Size ? fs : set_.metric == Metric::Alloc ? fa : files.size();
    else if (treeSort_ == tcModified) groupKey = newest;
    const bool byValue = treeSort_ != tcName && treeSort_ != tcDirs && treeSort_ != tcChange;
    for (const Item& d : dirs) {
        if (!placed && byValue && (treeDesc_ ? groupKey > d.key : groupKey < d.key)) addGroup();
        addRows(e, d.node, depth + 1);
    }
    if (!placed) addGroup();
}

int App::rowOf(Ref r) const {
    for (size_t i = 0; i < rows_.size(); ++i)
        if (!rows_[i].group && rows_[i].ref == r) return static_cast<int>(i);
    return -1;
}

void App::toggle(int i, int want) {
    if (i < 0 || i >= static_cast<int>(rows_.size()) || !rows_[i].canOpen) return;
    const TreeRow r = rows_[i];
    const bool open = want < 0 ? !r.open : want != 0;
    if (open == r.open) return;
    const u64 k = openKey(r.ref.scan, r.ref.node, r.group);
    if (open) open_.insert(k);
    else open_.erase(k);
    rebuildTree();
    redraw();
}

void App::select(Ref r, bool revealRow, bool remember) {
    const Store* s = store(r);
    if (!s || r.node == kNone) return;
    const Ref old = sel_;
    const u32 oldFolder = folderOf(old);
    if (revealRow) {
        bool changed = false;
        u32 child = r.node;
        for (u32 p = s->node(r.node).parent; p != kNone; child = p, p = s->node(p).parent) {
            changed |= open_.insert(openKey(r.scan, p, false)).second;
            if (child == r.node && !s->isDir(r.node) && s->dirs(p) > 0) changed |= open_.insert(openKey(r.scan, p, true)).second;
        }
        if (changed || rowOf(r) < 0) rebuildTree();
    }
    sel_ = r;
    if (remember && old && !(old == r)) {
        back_.push_back(old);
        if (back_.size() > 100) back_.erase(back_.begin());
    }
    const int row = rowOf(r);
    if (row >= 0) treeScroll_.show(static_cast<float>(row) * kRowH, kRowH);
    if (old.scan != r.scan || oldFolder != folderOf(r)) {
        mapPick_ = kNone;
        tableScroll_.jump(0);
        picked_.clear();
        focusLine_ = -1;
        mapStale_ = true;
        refreshView(true);
    } else if (view_ == View::Map && !s->isDir(r.node)) {
        mapPick_ = r.node;
    }
    redraw();
}

void App::expandTo(int levels) {
    open_.clear();
    for (auto& e : scans_) {
        const Store& s = e.scan->store();
        std::vector<std::pair<u32, int>> q{{0, 0}};
        // Cap what opens at once; nobody reads a tree with a million rows.
        for (size_t i = 0; i < q.size() && q.size() < 60000; ++i) {
            const auto [n, d] = q[i];
            if (d >= levels) continue;
            open_.insert(openKey(e.id, n, false));
            s.forChildren(n, [&](u32 c) {
                if (s.isDir(c)) q.push_back({c, d + 1});
            });
        }
    }
    rebuildTree();
    const int row = rowOf(sel_);
    if (row >= 0) treeScroll_.show(static_cast<float>(row) * kRowH, kRowH);
    redraw();
}

// ---- Right-hand side ---------------------------------------------------------------------------

void App::setView(View v) {
    if (view_ == v) return;
    view_ = v;
    picked_.clear();
    focusLine_ = -1;
    tableScroll_.jump(0);
    refreshView(false);
    redraw();
}

void App::refreshView(bool force) {
    Entry* e = current();
    const u32 dir = folderOf(sel_);
    if (!e || dir == kNone) {
        lines_.clear();
        return;
    }
    if (force) {
        mapStale_ = true;
        ++version_;
    }
    const bool needs = view_ == View::Types || view_ == View::Ages || view_ == View::Top || view_ == View::Map;
    if (needs && (force || breakdownScan_ != e->id || breakdownNode_ != dir)) {
        breakdownBusy_ = true;
        const int id = e->id;
        launch(jobBreakdown, [this, scan = e->scan, id, dir](const Cancel& c) -> std::function<void()> {
            auto b = std::make_shared<Breakdown>();
            if (!analyze(scan->store(), dir, 500, *b, c)) return nullptr;
            return [this, b, id, dir] {
                breakdown_ = std::move(*b);
                breakdownScan_ = id;
                breakdownNode_ = dir;
                breakdownBusy_ = false;
                rebuildLines();
                redraw();
            };
        });
    }
    if (view_ == View::History) history_ = readHistory(dataDir_ + L"\\history.tsv", e->scan->root());
    rebuildLines();
}

std::vector<Column> App::columns() const {
    switch (view_) {
        case View::Details: {
            std::vector<Column> c = {{L"Name", 0, false},   {L"Size", 84, true},   {L"On disk", 84, true},
                                     {L"% of folder", 140, true}, {L"Files", 72, true}, {L"Modified", 122, true}};
            if (compare_) c.insert(c.begin() + 2, {L"Change", 92, true});
            return c;
        }
        case View::Types:
            return {{L"Type", 0, false}, {L"Kind", 90, false}, {L"Size", 84, true}, {L"On disk", 84, true}, {L"Share", 170, true}, {L"Files", 80, true}};
        case View::Top:
        case View::Search:
            return {{L"Name", 0, false}, {L"Size", 84, true}, {L"Modified", 122, true}, {L"Folder", 0, false}};
        case View::Dupes: return {{L"Name", 0, false}, {L"Size", 84, true}, {L"Modified", 122, true}, {L"Folder", 0, false}};
        case View::Owners: return {{L"Owner", 0, false}, {L"Size", 84, true}, {L"On disk", 84, true}, {L"Share", 170, true}, {L"Files", 90, true}};
        case View::History: return {{L"Scanned", 0, false}, {L"Size", 100, true}, {L"Change", 100, true}, {L"On disk", 100, true}, {L"Files", 100, true}};
        default: return {};
    }
}

void App::rebuildLines() {
    Entry* e = current();
    // Keep the highlighted items highlighted when a running scan adds rows.
    std::set<u32> keep;
    u32 focus = kNone;
    for (int i : picked_)
        if (i < static_cast<int>(lines_.size())) keep.insert(lines_[i].node);
    if (focusLine_ >= 0 && focusLine_ < static_cast<int>(lines_.size())) focus = lines_[focusLine_].node;
    lines_.clear();
    if (e) {
        const Store& s = e->scan->store();
        const u32 dir = folderOf(sel_);
        switch (view_) {
            case View::Details:
                if (dir != kNone) s.forChildren(dir, [&](u32 i) { lines_.push_back({i}); });
                break;
            case View::Types:
                for (size_t i = 0; i < breakdown_.types.size(); ++i) lines_.push_back({kNone, static_cast<int>(i)});
                break;
            case View::Top:
                if (breakdownScan_ == e->id)
                    for (u32 i : breakdown_.top)
                        if (!s.removed(i)) lines_.push_back({i});
                break;
            case View::Search:
                if (searchIn_.scan == e->id)
                    for (u32 i : results_)
                        if (!s.removed(i)) lines_.push_back({i});
                break;
            case View::Owners:
                for (size_t i = 0; i < owners_.size(); ++i) lines_.push_back({kNone, static_cast<int>(i)});
                break;
            case View::History:
                for (size_t i = history_.size(); i-- > 0;) lines_.push_back({kNone, static_cast<int>(i)});
                break;
            case View::Dupes:
                if (dupesOf_.scan == e->id)
                    for (size_t g = 0; g < dupes_.size(); ++g) {
                        std::vector<Line> files;
                        for (u32 i : dupes_[g].files)
                            if (!s.removed(i)) files.push_back({i, static_cast<int>(g)});
                        if (files.size() < 2) continue;
                        lines_.push_back({kNone, static_cast<int>(g), true});
                        lines_.insert(lines_.end(), files.begin(), files.end());
                    }
                break;
            default: break;
        }
        sortLines();
    }
    picked_.clear();
    focusLine_ = -1;
    if (!keep.empty() || focus != kNone)
        for (size_t i = 0; i < lines_.size(); ++i) {
            const u32 n = lines_[i].node;
            if (n == kNone) continue;
            if (keep.count(n)) picked_.insert(static_cast<int>(i));
            if (n == focus) focusLine_ = static_cast<int>(i);
        }
    tableScroll_.content = static_cast<float>(lines_.size()) * kRowH;
    tableScroll_.target = std::clamp(tableScroll_.target, 0.0f, tableScroll_.limit());
    tableScroll_.pos = std::clamp(tableScroll_.pos, 0.0f, tableScroll_.limit());
}

void App::sortLines() {
    const int v = static_cast<int>(view_), col = sort_[v];
    const bool desc = desc_[v];
    if (view_ == View::Dupes || view_ == View::History || col < 0) return;
    const auto cols = columns();
    if (col >= static_cast<int>(cols.size())) return;
    const std::wstring_view title = cols[col].title;
    const Store* s = store(sel_);
    if (!s) return;
    Comparison* cmp = compare_ && compareScan_ == sel_.scan ? compare_.get() : nullptr;

    size_t cut = 0;
    if (lines_.size() > kMaxRows && lines_[0].node != kNone) {
        const bool byName = title == L"Name" || title == L"Folder";
        auto num = [&](const Line& l) -> u64 {
            if (title == L"On disk") return s->alloc(l.node);
            if (title == L"Modified") return s->mtime(l.node);
            if (title == L"Files") return s->isDir(l.node) ? s->files(l.node) : 1;
            if (title == L"% of folder") return metricOf(*s, l.node, set_.metric);
            return s->size(l.node);
        };
        std::nth_element(lines_.begin(), lines_.begin() + kMaxRows, lines_.end(), [&](const Line& a, const Line& b) {
            if (byName) {
                const int c = compareNoCase(s->name(a.node), s->name(b.node));
                return desc ? c > 0 : c < 0;
            }
            return desc ? num(a) > num(b) : num(a) < num(b);
        });
        cut = lines_.size() - kMaxRows;
        lines_.resize(kMaxRows);
    }

    struct Key {
        u64 n = 0;
        std::wstring t;
        Line line;
    };
    std::vector<Key> keys;
    keys.reserve(lines_.size());
    bool textual = false;
    for (const Line& l : lines_) {
        Key k;
        k.line = l;
        const Totals* t = l.index < 0              ? nullptr
                          : view_ == View::Types   ? &breakdown_.types[l.index].t
                          : view_ == View::Owners  ? &owners_[l.index].t
                                                   : nullptr;
        if (title == L"Size") k.n = t ? t->size : s->size(l.node);
        else if (title == L"On disk") k.n = t ? t->alloc : s->alloc(l.node);
        else if (title == L"Share") k.n = t ? t->get(set_.metric) : 0;
        else if (title == L"% of folder") k.n = metricOf(*s, l.node, set_.metric);
        else if (title == L"Files") k.n = t ? t->files : (s->isDir(l.node) ? s->files(l.node) : 1);
        else if (title == L"Modified") k.n = s->mtime(l.node);
        else if (title == L"Change") k.n = cmp ? static_cast<u64>(cmp->delta(l.node, set_.metric)) ^ (1ull << 63) : 0;
        else {
            textual = true;
            if (title == L"Folder") k.t = s->path(s->node(l.node).parent);
            else if (title == L"Kind") k.t = categoryName(breakdown_.types[l.index].category);
            else if (view_ == View::Types) k.t = breakdown_.types[l.index].ext;
            else if (view_ == View::Owners) k.t = owners_[l.index].name;
            else k.t = s->name(l.node);
        }
        keys.push_back(std::move(k));
    }
    std::stable_sort(keys.begin(), keys.end(), [&](const Key& a, const Key& b) {
        if (textual) {
            const int c = compareNoCase(a.t, b.t);
            return desc ? c > 0 : c < 0;
        }
        return desc ? a.n > b.n : a.n < b.n;
    });
    for (size_t i = 0; i < keys.size(); ++i) lines_[i] = keys[i].line;
    if (cut) {
        Line more;
        more.header = true;
        more.hidden = static_cast<u32>(cut);
        lines_.push_back(more);
    }
}

void App::rebuildChart() {
    const Ref of{sel_.scan, folderOf(sel_)};
    if (chartOf_ == of && chartMetric_ == set_.metric && chartVersion_ == version_) return;
    chartOf_ = of;
    chartMetric_ = set_.metric;
    chartVersion_ = version_;
    chart_.clear();
    chartRest_ = chartTotal_ = chartRestCount_ = 0;
    const Store* s = store(of);
    if (!s || of.node == kNone) return;
    const bool hasDirs = s->dirs(of.node) > 0;
    std::vector<std::pair<u64, u32>> v;
    u64 loose = 0, looseCount = 0;
    s->forChildren(of.node, [&](u32 i) {
        const u64 m = metricOf(*s, i, set_.metric);
        chartTotal_ += m;
        if (hasDirs && !s->isDir(i)) {
            loose += m;
            ++looseCount;
        } else if (m) {
            v.push_back({m, i});
        }
    });
    constexpr size_t kKeep = 100;
    if (v.size() > kKeep) {
        std::nth_element(v.begin(), v.begin() + kKeep, v.end(), std::greater<>());
        for (size_t i = kKeep; i < v.size(); ++i) chartRest_ += v[i].first;
        chartRestCount_ = static_cast<u32>(v.size() - kKeep);
        v.resize(kKeep);
    }
    for (auto& [m, i] : v) chart_.push_back({i, std::wstring(s->name(i)), m});
    if (loose) chart_.push_back({kNone, formatCount(looseCount) + (looseCount == 1 ? L" file here" : L" files here"), loose});
    std::sort(chart_.begin(), chart_.end(), [](const ChartPart& a, const ChartPart& b) { return a.value > b.value; });
}

std::wstring App::metricText(u64 v) const { return set_.metric == Metric::Files ? formatCount(v) : formatSize(v, set_.unit); }

std::wstring App::cell(const Line& l, int col) {
    const auto cols = columns();
    const std::wstring_view title = cols[col].title;
    const Store* s = store(sel_);
    if (!s) return L"";
    if (view_ == View::Types || view_ == View::Owners) {
        const Totals& t = view_ == View::Types ? breakdown_.types[l.index].t : owners_[l.index].t;
        if (title == L"Type") return breakdown_.types[l.index].ext.empty() ? L"(no extension)" : L"." + breakdown_.types[l.index].ext;
        if (title == L"Kind") return categoryName(breakdown_.types[l.index].category);
        if (title == L"Owner") return owners_[l.index].name;
        if (title == L"Size") return formatSize(t.size, set_.unit);
        if (title == L"On disk") return formatSize(t.alloc, set_.unit);
        if (title == L"Files") return formatCount(t.files);
        if (title == L"Share") {
            u64 all = 0;
            if (view_ == View::Types) all = breakdown_.all.get(set_.metric);
            else
                for (auto& o : owners_) all += o.t.get(set_.metric);
            return formatPercent(static_cast<double>(t.get(set_.metric)) / static_cast<double>(std::max<u64>(all, 1)));
        }
        return L"";
    }
    if (view_ == View::History) {
        const HistoryPoint& p = history_[l.index];
        if (title == L"Scanned") return formatDate(p.when);
        if (title == L"Size") return formatSize(p.size, set_.unit);
        if (title == L"On disk") return formatSize(p.alloc, set_.unit);
        if (title == L"Files") return formatCount(p.files);
        if (title == L"Change")
            return l.index == 0 ? L"" : formatDelta(static_cast<i64>(p.size) - static_cast<i64>(history_[l.index - 1].size), set_.unit);
        return L"";
    }
    if (l.hidden) return col ? L"" : formatCount(l.hidden) + L" more not listed. Sort by another column or search to reach them.";
    if (l.header) {
        const DuplicateGroup& g = dupes_[l.index];
        u64 left = 0;
        for (u32 i : g.files) left += s->removed(i) ? 0 : 1;
        return col ? L"" : formatCount(left) + L" copies of " + formatSize(g.size, set_.unit) + L"  •  " +
                               formatSize(g.size * (left - 1), set_.unit) + L" could be freed";
    }
    const u32 n = l.node;
    if (title == L"Name") return std::wstring(s->name(n));
    if (title == L"Size") return formatSize(s->size(n), set_.unit);
    if (title == L"On disk") return formatSize(s->alloc(n), set_.unit);
    if (title == L"Files") return s->isDir(n) ? formatCount(s->files(n)) : L"";
    if (title == L"Modified") return formatDate(s->mtime(n));
    if (title == L"Folder") return s->path(s->node(n).parent);
    if (title == L"% of folder") {
        const u64 all = metricOf(*s, s->node(n).parent, set_.metric);
        return formatPercent(static_cast<double>(metricOf(*s, n, set_.metric)) / static_cast<double>(std::max<u64>(all, 1)));
    }
    if (title == L"Change" && compare_ && compareScan_ == sel_.scan) {
        if (compare_->match(n) == kNone) return L"new";
        const i64 d = compare_->delta(n, set_.metric);
        if (d == 0) return L"–";
        if (set_.metric == Metric::Files) return (d > 0 ? L"+" : L"−") + formatCount(static_cast<u64>(d > 0 ? d : -d));
        return formatDelta(d, set_.unit);
    }
    return L"";
}

TableData App::tableData() {
    TableData t;
    static const wchar_t* names[] = {L"Treemap", L"Chart", L"Contents", L"File types", L"Age of files", L"Largest files",
                                     L"Owners", L"History", L"Duplicates", L"Search results"};
    t.title = std::wstring(names[static_cast<int>(view_)]) + L" – " + pathOf({sel_.scan, folderOf(sel_)});
    if (view_ == View::Ages) {
        t.header = {L"Last changed", L"Size", L"On disk", L"Files"};
        for (auto& a : breakdown_.ages)
            t.rows.push_back({a.label, formatSize(a.t.size, set_.unit), formatSize(a.t.alloc, set_.unit), formatCount(a.t.files)});
        return t;
    }
    const auto cols = columns();
    for (auto& c : cols) t.header.push_back(c.title);
    for (auto& l : lines_) {
        std::vector<std::wstring> r;
        for (int c = 0; c < static_cast<int>(cols.size()); ++c) r.push_back(cell(l, c));
        t.rows.push_back(std::move(r));
    }
    return t;
}

std::vector<u32> App::pickedNodes() {
    std::vector<u32> out;
    for (int i : picked_)
        if (i < static_cast<int>(lines_.size()) && lines_[i].node != kNone) out.push_back(lines_[i].node);
    return out;
}

// ---- Jobs --------------------------------------------------------------------------------------

void App::runSearch() {
    Entry* e = current();
    std::wstring text(static_cast<size_t>(GetWindowTextLengthW(edit_)), L'\0');
    GetWindowTextW(edit_, text.data(), static_cast<int>(text.size()) + 1);
    searchText_ = text;
    if (!e || text.find_first_not_of(L' ') == std::wstring::npos) {
        cancelJob(jobSearch);
        searchBusy_ = false;
        results_.clear();
        searchError_.clear();
        if (view_ == View::Search) rebuildLines();
        redraw();
        return;
    }
    const Query q = parseQuery(text, searchError_);
    if (view_ != View::Search) setView(View::Search);
    if (!searchError_.empty()) {
        results_.clear();
        rebuildLines();
        redraw();
        return;
    }
    searchBusy_ = true;
    const Ref in{e->id, folderOf(sel_)};
    launch(jobSearch, [this, scan = e->scan, q, in](const Cancel& c) -> std::function<void()> {
        auto r = std::make_shared<std::vector<u32>>();
        auto err = std::make_shared<std::wstring>();
        if (!search(scan->store(), in.node, q, *r, *err, c)) return nullptr;
        // Show the biggest first; beyond this nobody scrolls, and sorting names of millions is slow.
        constexpr size_t kMax = 50000;
        const Store& s = scan->store();
        if (r->size() > kMax) {
            std::nth_element(r->begin(), r->begin() + kMax, r->end(), [&](u32 a, u32 b) { return s.size(a) > s.size(b); });
            r->resize(kMax);
        }
        return [this, r, err, in] {
            results_ = std::move(*r);
            searchError_ = *err;
            searchIn_ = in;
            searchBusy_ = false;
            if (view_ == View::Search) rebuildLines();
            redraw();
        };
    });
    redraw();
}

void App::startOwners() {
    Entry* e = current();
    const u32 dir = folderOf(sel_);
    if (!e || dir == kNone) return;
    ownersBusy_ = true;
    owners_.clear();
    ownersDone_ = std::make_shared<std::atomic<u64>>(0);
    ownersOf_ = {e->id, dir};
    rebuildLines();
    launch(jobOwners, [this, scan = e->scan, dir, done = ownersDone_](const Cancel& c) -> std::function<void()> {
        auto r = std::make_shared<std::vector<OwnerRow>>();
        if (!analyzeOwners(scan->store(), dir, *r, done.get(), c)) return nullptr;
        return [this, r] {
            owners_ = std::move(*r);
            ownersBusy_ = false;
            rebuildLines();
            redraw();
        };
    });
    redraw();
}

void App::startDuplicates() {
    Entry* e = current();
    const u32 dir = folderOf(sel_);
    if (!e || dir == kNone) return;
    dupesBusy_ = true;
    dupes_.clear();
    dupProgress_ = std::make_shared<DuplicateProgress>();
    dupesOf_ = {e->id, dir};
    rebuildLines();
    launch(jobDupes, [this, scan = e->scan, dir, min = set_.dupMin, p = dupProgress_](const Cancel& c) -> std::function<void()> {
        auto r = std::make_shared<std::vector<DuplicateGroup>>();
        if (!findDuplicates(scan->store(), dir, min, *r, *p, c)) return nullptr;
        return [this, r] {
            dupes_ = std::move(*r);
            dupesBusy_ = false;
            rebuildLines();
            redraw();
        };
    });
    redraw();
}

void App::pickDuplicates(int mode) {
    picked_.clear();
    const Store* s = store(dupesOf_);
    if (s && mode < 2)
        for (size_t i = 0; i < lines_.size();) {
            if (!lines_[i].header) {
                ++i;
                continue;
            }
            size_t end = i + 1, keep = i + 1;
            for (; end < lines_.size() && !lines_[end].header; ++end) {
                const u32 a = s->mtime(lines_[end].node), b = s->mtime(lines_[keep].node);
                if (mode == 0 ? a > b : a < b) keep = end;
            }
            for (size_t k = i + 1; k < end; ++k)
                if (k != keep) picked_.insert(static_cast<int>(k));  // one copy of each group always stays
            i = end;
        }
    redraw();
}

void App::ensureMap(int pw, int ph) {
    Entry* e = current();
    const u32 dir = folderOf(sel_);
    if (!e || dir == kNone || pw < 8 || ph < 8) return;
    const bool same = map_ && map_->root == dir && mapScan_ == e->id && map_->width == pw && map_->height == ph &&
                      mapMetric_ == set_.metric && mapDark_ == t_->dark;
    if (same && !mapStale_) return;
    if (mapBusy_ && !mapStale_ && wantMapW_ == pw && wantMapH_ == ph && mapMetric_ == set_.metric && mapDark_ == t_->dark) return;
    mapStale_ = false;
    mapBusy_ = true;
    wantMapW_ = pw;
    wantMapH_ = ph;
    mapMetric_ = set_.metric;
    mapDark_ = t_->dark;
    TreemapStyle st;
    st.background = t_->panel | 0xFF000000;
    st.folder = t_->dark ? 0xFF2B333A : 0xFFDDE5E1;
    st.folderAlt = t_->dark ? 0xFF36404A : 0xFFCCD7D2;
    for (int i = 0; i < kCategories; ++i) st.category[i] = t_->category[i];
    st.scale = scale_;
    launch(jobMap, [this, scan = e->scan, id = e->id, dir, pw, ph, st, m = set_.metric](const Cancel& c) -> std::function<void()> {
        auto map = std::make_shared<Treemap>();
        if (!buildTreemap(scan->store(), dir, m, pw, ph, st, *map, c)) return nullptr;
        return [this, map, id] {
            map_ = map;
            mapScan_ = id;
            mapBusy_ = false;
            mapBitmapOf_ = nullptr;
            redraw();
        };
    });
}

}  // namespace ui
