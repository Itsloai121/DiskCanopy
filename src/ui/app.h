// The main window. State lives here; painting, input and commands are split over several .cpp files.
#pragma once
#include "core/files.h"
#include "core/treemap.h"
#include "gfx.h"

#include <shlobj.h>

#include <map>
#include <set>
#include <thread>
#include <unordered_set>

namespace ui {

using namespace dc;

struct Theme {
    Color window, panel, raised, hover, border, text, muted, accent, accentText, bar, selection, danger, good, grid;
    Color category[kCategories];
    Color series[8];
    bool dark;
};
const Theme& darkTheme();
const Theme& lightTheme();

enum class View { Map, Chart, Details, Types, Ages, Top, Owners, History, Dupes, Search, Count };
constexpr int kViews = static_cast<int>(View::Count);

enum TreeCol { tcName, tcSize, tcAlloc, tcPercent, tcFiles, tcDirs, tcModified, tcChange, tcCount };

enum Id : int {
    idNone, idScan, idStopRefresh, idMetric, idUnit, idExpand, idExport, idTurbo, idTheme, idMore, idSearch, idClearSearch, idUp,
    idCrumb, idTab, idTreeRow, idTreeChevron, idTreeHead, idTableRow, idTableHead, idSplitter, idTreeBar, idTableBar,
    idDrive, idCard, idPick, idOpenSaved, idMap, idChartMode, idChartItem, idOwnersStart, idDupStart, idDupMin, idDupSelect,
    idDeletePicked, idStopCompare, idHistoryPlot, idTableCheck, idToastClose
};

struct Hot {
    R r;
    int id = idNone;
    int arg = 0;
    std::wstring tip;
};

struct Ref {
    int scan = -1;  // Entry::id
    u32 node = kNone;
    bool operator==(const Ref&) const = default;
    explicit operator bool() const { return scan >= 0 && node != kNone; }
};

struct Entry {  // one root in the tree
    int id;
    std::shared_ptr<Scan> scan;
    bool saved = false;  // loaded from a file
    bool seenDone = false;
};

struct TreeRow {
    Ref ref;
    int depth = 0;
    bool group = false;  // "[12 files]"
    bool open = false, canOpen = false;
    u64 size = 0, alloc = 0;
    u32 files = 0;
    u32 hidden = 0;  // >0: "N more files" at the end of a very long list
};

struct Scroller {
    float pos = 0, target = 0;
    float content = 0, view = 0;
    float limit() const { return std::max(0.0f, content - view); }
    void by(float d) { target = std::clamp(target + d, 0.0f, limit()); }
    void jump(float p) { pos = target = std::clamp(p, 0.0f, limit()); }
    void show(float top, float height);
};

struct Column {
    const wchar_t* title;
    float width;  // 0 = takes the remaining space
    bool right;
};

struct Line {  // one row of the right-hand table
    u32 node = kNone;
    int index = -1;      // into the types / owners / duplicate groups / history
    bool header = false;
    u32 hidden = 0;
};

struct ChartPart {
    u32 node = kNone;  // kNone = the loose files of the folder
    std::wstring name;
    u64 value = 0;
};

struct Settings {
    int theme = 0;  // 0 follow Windows, 1 light, 2 dark
    Unit unit = Unit::Auto;
    Metric metric = Metric::Size;
    float split = 0.46f;
    bool donut = true;
    bool keepHistory = true;
    u64 dupMin = 1 << 20;
    std::wstring excludes;
    int x = CW_USEDEFAULT, y = CW_USEDEFAULT, w = 1320, h = 840;
    bool maximized = false;
};

class App {
public:
    bool create(HINSTANCE inst, bool show, const std::wstring& dataDir);
    void startScan(const std::wstring& path);
    void openSaved(const std::wstring& file);
    int loop();
    HWND hwnd() const { return hwnd_; }
#ifdef DC_UITEST
    int runScript(const std::wstring& file);
#endif

private:
    // window.cpp
    static LRESULT CALLBACK proc(HWND, UINT, WPARAM, LPARAM);
    LRESULT handle(UINT, WPARAM, LPARAM);
    void onMouseMove(float x, float y);
    void onButton(float x, float y, bool twice, bool right);
    void onWheel(float x, float y, float delta);
    bool onKey(WPARAM key);
    void onChar(wchar_t c);
    void onTimer(UINT_PTR id);
    void onScanDone(int id);
    const Hot* hotAt(float x, float y) const;
    void placeEdit();
    void applyTheme();
    void redraw() { InvalidateRect(hwnd_, nullptr, FALSE); }
    void loadSettings();
    void saveSettings();
    bool keyDown(int vk) const;

    // paint.cpp
    void paintWindow();
    void paint(Gfx& g, float w, float h);
    void paintStart(R area);
    void paintToolbar(R r);
    void paintTree(R r);
    void paintDrives(R r);
    void paintHeader(R r);
    void paintTabs(R r);
    void paintView(R r);
    void paintMap(R r);
    void paintChart(R r);
    void paintAges(R r);
    void paintHistory(R r);
    void paintTable(R r);
    void paintStatus(R r);
    void paintTip(float w, float h);
    void paintToast(float w, float h);
    void paintEmpty(R r, wchar_t glyph, std::wstring_view title, std::wstring_view text);
    void paintProgress(R r, double fraction, std::wstring_view label);
    void scrollbar(R track, Scroller& s, int id);
    bool button(R r, int id, wchar_t glyph, std::wstring_view label, bool strong = false, bool on = false,
                std::wstring tip = {}, bool menu = false);
    void hot(R r, int id, int arg = 0, std::wstring tip = {});
    bool isHot(int id, int arg = 0) const { return hover_.id == id && hover_.arg == arg; }
    void bar(R r, double fraction, Color c);
    std::wstring fileIconKey(const Store& s, u32 node) const;
    std::wstring metricText(u64 v) const;

    // model.cpp
    Entry* entry(int id);
    Entry* current() { return entry(sel_.scan); }
    const Store* store(Ref r);
    u32 folderOf(Ref r);                 // the selected folder, or the folder of the selected file
    void rebuildTree();
    void addRows(Entry& e, u32 node, int depth);
    void select(Ref r, bool reveal = true, bool remember = true);
    void toggle(int row, int open = -1);  // -1 toggle, 0 close, 1 open
    void expandTo(int levels);
    int rowOf(Ref r) const;
    void setView(View v);
    void refreshView(bool force);
    void rebuildLines();
    void rebuildChart();
    void sortLines();
    std::vector<Column> columns() const;
    std::wstring cell(const Line& l, int col);
    std::vector<u32> pickedNodes();
    void runSearch();
    void startOwners();
    void startDuplicates();
    void pickDuplicates(int mode);       // 0 keep newest, 1 keep oldest, 2 none
    void ensureMap(int pw, int ph);
    void launch(int kind, std::function<std::function<void()>(const Cancel&)> work);
    void cancelJob(int kind) { ++*jobs_[kind]; }
    void toast(std::wstring text, bool error = false);
    TableData tableData();

    // actions.cpp
    void command(int id, int arg, POINT screen);
    int popup(HMENU menu, POINT screen);
    void scanMenu(POINT p);
    void moreMenu(POINT p);
    void exportMenu(POINT p);
    void itemMenu(std::vector<u32> nodes, int scan, POINT p);
    void shellMenu(const std::wstring& path, POINT p);
    void pickFolder();
    void openPath(const std::wstring& path);
    void reveal(const std::wstring& path);
    void properties(const std::wstring& path);
    void copyText(const std::wstring& text);
    void removeItems(std::vector<u32> nodes, int scan, bool permanent);
#ifdef DC_UITEST
    std::wstring deleteOnlyIn_, lastQuestion_;
#endif
    void refreshItem(Ref r);
    void closeScan(int id);
    void saveScan();
    void compareWith();
    void exportFolders(bool files);
    void exportView();
    void restartElevated();
    void editExcludes();
    bool explorerMenuInstalled() const;
    void setExplorerMenu(bool on);
    void about();
    std::wstring fileDialog(bool save, const wchar_t* title, const std::vector<std::pair<const wchar_t*, const wchar_t*>>& types,
                            const std::wstring& name, bool folder = false);
    std::wstring pathOf(Ref r);

    HINSTANCE inst_ = nullptr;
    HWND hwnd_ = nullptr, edit_ = nullptr;
    HFONT editFont_ = nullptr;
    HBRUSH editBrush_ = nullptr;
    Shared shared_;
    std::unique_ptr<Gfx> window_;       // resources tied to the window's render target
    ComPtr<ID2D1HwndRenderTarget> target_;
    Gfx* g_ = nullptr;                  // only valid while painting
    float scale_ = 1;
    const Theme* t_ = nullptr;
    Settings set_;
    std::wstring dataDir_;
    bool visible_ = true;
    bool elevated_ = false;

    std::vector<Hot> hots_;
    Hot hover_;
    float mx_ = -1, my_ = -1;
    u64 hoverSince_ = 0;
    int drag_ = 0;                      // idSplitter, idTreeBar, idTableBar
    float dragOffset_ = 0;
    bool tracking_ = false;
    bool animating_ = false;
    u64 lastFrame_ = 0;

    std::vector<Entry> scans_;
    int nextId_ = 0;
    std::vector<VolumeInfo> drives_;
    Ref sel_;
    std::vector<Ref> back_;
    std::unordered_set<u64> open_;
    std::vector<TreeRow> rows_;
    int treeSort_ = tcSize;
    bool treeDesc_ = true;
    Scroller treeScroll_;
    R treeBody_, tableBody_, mapRect_, editRect_, tableTrack_, treeTrack_;
    float splitX_ = 0;
    bool treeFocus_ = true;
    std::wstring typed_;
    u64 typedAt_ = 0;
    std::map<int, std::vector<std::wstring>> reopen_;  // folders to open again after a refresh
    std::map<int, std::wstring> reselect_;

    View view_ = View::Map;
    std::vector<Line> lines_;
    int sort_[kViews];
    bool desc_[kViews];
    Scroller tableScroll_;
    int focusLine_ = -1, anchorLine_ = -1;
    std::set<int> picked_;
    int breakdownScan_ = -1;
    u32 breakdownNode_ = kNone;
    Breakdown breakdown_;
    bool breakdownBusy_ = false;

    std::shared_ptr<Treemap> map_;
    int mapScan_ = -1;
    Metric mapMetric_ = Metric::Size;
    bool mapDark_ = true;
    int wantMapW_ = 0, wantMapH_ = 0;
    bool mapBusy_ = false, mapStale_ = true;
    ComPtr<ID2D1Bitmap> mapBitmap_;
    const Treemap* mapBitmapOf_ = nullptr;
    Gfx* mapBitmapOwner_ = nullptr;
    u32 mapPick_ = kNone;
    std::vector<ChartPart> chart_;      // largest first
    u64 chartRest_ = 0, chartTotal_ = 0;
    u32 chartRestCount_ = 0;
    Ref chartOf_;
    Metric chartMetric_ = Metric::Size;
    u64 chartVersion_ = 0, version_ = 1;  // version_ grows whenever the numbers may have changed
    std::vector<u32> chartNodes_;       // what each chart part stands for

    std::wstring searchText_, searchError_;
    std::vector<u32> results_;
    Ref searchIn_;
    bool searchBusy_ = false;

    std::vector<OwnerRow> owners_;
    Ref ownersOf_;
    bool ownersBusy_ = false;
    std::shared_ptr<std::atomic<u64>> ownersDone_;

    std::vector<DuplicateGroup> dupes_;
    Ref dupesOf_;
    bool dupesBusy_ = false;
    std::shared_ptr<DuplicateProgress> dupProgress_;

    std::vector<HistoryPoint> history_;
    std::shared_ptr<Comparison> compare_;
    int compareScan_ = -1;

    std::shared_ptr<std::atomic<u64>> jobs_[6];  // generation counters; a job stops when its number changes
    std::shared_ptr<std::atomic<int>> jobsRunning_ = std::make_shared<std::atomic<int>>(0);

    std::wstring toast_;
    bool toastError_ = false;
    u64 toastUntil_ = 0;
    u64 lastLive_ = 0;
    ComPtr<IUnknown> shellMenu2_;
};

enum JobKind { jobBreakdown, jobMap, jobSearch, jobOwners, jobDupes, jobFile };

constexpr UINT WM_APP_CALL = WM_APP + 1;      // lParam: std::function<void()>*
constexpr UINT WM_APP_SCANDONE = WM_APP + 2;  // wParam: Entry::id
constexpr float kRowH = 26, kHeadH = 28;
constexpr size_t kMaxRows = 20000;  // per folder; beyond this, search is the better tool

}  // namespace ui
