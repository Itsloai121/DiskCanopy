// Reports, saved scans and size history.
#pragma once
#include "analysis.h"
#include "scanner.h"

namespace dc {

enum class ReportFormat { Csv, Text, Html, Xml };
ReportFormat reportFormatFor(std::wstring_view path);

struct ReportOptions {
    ReportFormat format = ReportFormat::Csv;
    int maxDepth = -1;   // -1 = everything
    bool files = false;  // folders only by default
    Unit unit = Unit::Auto;
};
bool exportTree(const Scan& scan, u32 top, const ReportOptions& o, const std::wstring& file, std::wstring& error);

struct TableData {  // what a list view is showing
    std::wstring title;
    std::vector<std::wstring> header;
    std::vector<std::vector<std::wstring>> rows;
};
bool exportTable(const TableData& t, ReportFormat f, const std::wstring& file, std::wstring& error);
std::wstring tableToText(const TableData& t);  // tab separated, for the clipboard

bool saveSnapshot(const Scan& scan, const std::wstring& file, std::wstring& error);
std::unique_ptr<Scan> loadSnapshot(const std::wstring& file, std::wstring& error);

// Looks up what each item of `now` was in `before`.
class Comparison {
public:
    Comparison(std::shared_ptr<const Scan> now, std::shared_ptr<const Scan> before);
    u32 match(u32 node);  // kNone = new
    i64 delta(u32 node, Metric m);
    const Scan& before() const { return *before_; }
    const Scan* now() const { return now_.get(); }

private:
    std::shared_ptr<const Scan> now_, before_;
    std::vector<u32> map_;  // cache: 0 = not looked up, 1 = new, otherwise index + 2
};

struct HistoryPoint {
    u32 when = 0;
    u64 size = 0, alloc = 0, files = 0;
};
void appendHistory(const std::wstring& file, const Scan& scan);
std::vector<HistoryPoint> readHistory(const std::wstring& file, std::wstring_view root);

bool writeFile(const std::wstring& path, std::string_view data, std::wstring& error);
bool readFile(const std::wstring& path, std::string& data);

// True for drive roots, the given folders, anything that contains one of them, and everything
// inside `windows` except what is in its Temp folder.
bool protectedPath(std::wstring_view path, const std::vector<std::wstring>& folders, std::wstring_view windows);

}  // namespace dc
