#include "gfx.h"

#include <commctrl.h>
#include <commoncontrols.h>
#include <shellapi.h>

#include <cmath>

#pragma comment(lib, "d2d1.lib")
#pragma comment(lib, "dwrite.lib")
#pragma comment(lib, "windowscodecs.lib")
#pragma comment(lib, "shell32.lib")
#pragma comment(lib, "ole32.lib")

namespace ui {

static D2D1_COLOR_F toF(Color c) {
    return {static_cast<float>((c >> 16) & 255) / 255.0f, static_cast<float>((c >> 8) & 255) / 255.0f,
            static_cast<float>(c & 255) / 255.0f, static_cast<float>(c >> 24) / 255.0f};
}

Color mix(Color a, Color b, float t) {
    u32 r = 0;
    for (int s = 0; s < 32; s += 8) {
        const float x = static_cast<float>((a >> s) & 255), y = static_cast<float>((b >> s) & 255);
        r |= static_cast<u32>(x + (y - x) * t + 0.5f) << s;
    }
    return r;
}

Color inkOn(Color c) {
    auto lin = [](u32 v) {
        const float f = static_cast<float>(v) / 255.0f;
        return f <= 0.04045f ? f / 12.92f : std::pow((f + 0.055f) / 1.055f, 2.4f);
    };
    const float l = 0.2126f * lin((c >> 16) & 255) + 0.7152f * lin((c >> 8) & 255) + 0.0722f * lin(c & 255);
    return (l + 0.05f) * (l + 0.05f) > 1.05f * 0.058f ? 0xFF101417 : 0xFFFFFFFF;
}

static bool fontExists(IDWriteFactory* dw, const wchar_t* name) {
    ComPtr<IDWriteFontCollection> fonts;
    UINT32 i;
    BOOL ok = FALSE;
    return SUCCEEDED(dw->GetSystemFontCollection(&fonts)) && SUCCEEDED(fonts->FindFamilyName(name, &i, &ok)) && ok;
}

bool Shared::init() {
    if (FAILED(D2D1CreateFactory(D2D1_FACTORY_TYPE_SINGLE_THREADED, d2d.GetAddressOf()))) return false;
    if (FAILED(DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED, __uuidof(IDWriteFactory),
                                   reinterpret_cast<IUnknown**>(dwrite.GetAddressOf()))))
        return false;
    if (FAILED(CoCreateInstance(CLSID_WICImagingFactory, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&wic)))) return false;

    const wchar_t* face = fontExists(dwrite.Get(), L"Segoe UI Variable Text") ? L"Segoe UI Variable Text" : L"Segoe UI";
    const wchar_t* icons = fontExists(dwrite.Get(), L"Segoe Fluent Icons") ? L"Segoe Fluent Icons" : L"Segoe MDL2 Assets";
    const struct {
        Font f;
        const wchar_t* face;
        float size;
        DWRITE_FONT_WEIGHT weight;
    } defs[] = {{Font::Body, face, 12.5f, DWRITE_FONT_WEIGHT_NORMAL},
                {Font::Small, face, 11.5f, DWRITE_FONT_WEIGHT_NORMAL},
                {Font::Semi, face, 12.5f, DWRITE_FONT_WEIGHT_SEMI_BOLD},
                {Font::Title, face, 17.0f, DWRITE_FONT_WEIGHT_SEMI_BOLD},
                {Font::Big, face, 26.0f, DWRITE_FONT_WEIGHT_SEMI_BOLD},
                {Font::Icon, icons, 15.0f, DWRITE_FONT_WEIGHT_NORMAL},
                {Font::IconSmall, icons, 9.5f, DWRITE_FONT_WEIGHT_NORMAL},
                {Font::IconBig, icons, 30.0f, DWRITE_FONT_WEIGHT_NORMAL}};
    for (const auto& d : defs) {
        auto& f = fonts[static_cast<int>(d.f)];
        if (FAILED(dwrite->CreateTextFormat(d.face, nullptr, d.weight, DWRITE_FONT_STYLE_NORMAL, DWRITE_FONT_STRETCH_NORMAL,
                                            d.size, L"en-us", &f)))
            return false;
        f->SetWordWrapping(DWRITE_WORD_WRAPPING_NO_WRAP);
        f->SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER);
        DWRITE_TRIMMING tr{DWRITE_TRIMMING_GRANULARITY_CHARACTER, 0, 0};
        ComPtr<IDWriteInlineObject> dots;
        dwrite->CreateEllipsisTrimmingSign(f.Get(), &dots);
        if (d.f != Font::Icon && d.f != Font::IconSmall && d.f != Font::IconBig) f->SetTrimming(&tr, dots.Get());
    }
    return true;
}

Gfx::Gfx(Shared& s, ComPtr<ID2D1RenderTarget> target, float sc) : shared(s), rt(std::move(target)), scale(sc) {
    rt->CreateSolidColorBrush(D2D1::ColorF(0), &brush_);
    rt->SetTextAntialiasMode(D2D1_TEXT_ANTIALIAS_MODE_CLEARTYPE);
}

ID2D1SolidColorBrush* Gfx::use(Color c) {
    brush_->SetColor(toF(c));
    return brush_.Get();
}

void Gfx::fill(R r, Color c) { rt->FillRectangle(rect(r), use(c)); }
void Gfx::round(R r, float rad, Color c) { rt->FillRoundedRectangle({rect(r), rad, rad}, use(c)); }
void Gfx::outline(R r, float rad, Color c, float w) {
    D2D1_RECT_F q = rect(r);
    const float h = w / 2;
    q = {q.left + h, q.top + h, q.right - h, q.bottom - h};
    rt->DrawRoundedRectangle({q, rad, rad}, use(c), w);
}
void Gfx::line(float x0, float y0, float x1, float y1, Color c, float w) { rt->DrawLine({x0, y0}, {x1, y1}, use(c), w); }
void Gfx::ellipse(float cx, float cy, float rad, Color c) { rt->FillEllipse({{cx, cy}, rad, rad}, use(c)); }

Gfx::Laid& Gfx::lay(std::wstring_view s, Font f, Align a, float w, float h) {
    if (texts_.size() > 6000) texts_.clear();
    key_.assign(s);
    key_ += static_cast<wchar_t>(1 + static_cast<int>(f) * 4 + static_cast<int>(a));
    key_ += static_cast<wchar_t>(std::lround(w * 4) & 0xFFFF);
    key_ += static_cast<wchar_t>(std::lround(h * 4) & 0xFFFF);
    auto [it, fresh] = texts_.try_emplace(key_);
    if (fresh) {
        auto* fmt = shared.fonts[static_cast<int>(f)].Get();
        if (SUCCEEDED(shared.dwrite->CreateTextLayout(s.data(), static_cast<UINT32>(s.size()), fmt, w, h, &it->second.layout))) {
            it->second.layout->SetTextAlignment(a == Align::Left    ? DWRITE_TEXT_ALIGNMENT_LEADING
                                                : a == Align::Right ? DWRITE_TEXT_ALIGNMENT_TRAILING
                                                                    : DWRITE_TEXT_ALIGNMENT_CENTER);
            DWRITE_TEXT_METRICS m{};
            it->second.layout->GetMetrics(&m);
            it->second.width = m.widthIncludingTrailingWhitespace;
        }
    }
    return it->second;
}

void Gfx::text(std::wstring_view s, R r, Color c, Font f, Align a) {
    if (s.empty() || r.w <= 2) return;
    if (auto& l = lay(s, f, a, r.w, r.h); l.layout)
        rt->DrawTextLayout({r.x, r.y}, l.layout.Get(), use(c), D2D1_DRAW_TEXT_OPTIONS_CLIP);
}

void Gfx::icon(wchar_t g, R r, Color c, Font f) {
    if (auto& l = lay({&g, 1}, f, Align::Center, r.w, r.h); l.layout) rt->DrawTextLayout({r.x, r.y}, l.layout.Get(), use(c));
}

float Gfx::width(std::wstring_view s, Font f) { return lay(s, f, Align::Left, 4000, 40).width; }

void Gfx::arc(float cx, float cy, float in, float out, float from, float sweep, Color c) {
    if (sweep <= 0) return;
    sweep = std::min(sweep, 6.28300f);
    auto at = [&](float ang, float rad) { return D2D1_POINT_2F{cx + rad * std::sin(ang), cy - rad * std::cos(ang)}; };
    ComPtr<ID2D1PathGeometry> g;
    ComPtr<ID2D1GeometrySink> k;
    if (FAILED(shared.d2d->CreatePathGeometry(&g)) || FAILED(g->Open(&k))) return;
    const auto size = sweep > 3.14159f ? D2D1_ARC_SIZE_LARGE : D2D1_ARC_SIZE_SMALL;
    k->BeginFigure(at(from, out), D2D1_FIGURE_BEGIN_FILLED);
    k->AddArc({at(from + sweep, out), {out, out}, 0, D2D1_SWEEP_DIRECTION_CLOCKWISE, size});
    k->AddLine(at(from + sweep, in));
    k->AddArc({at(from, in), {in, in}, 0, D2D1_SWEEP_DIRECTION_COUNTER_CLOCKWISE, size});
    k->EndFigure(D2D1_FIGURE_END_CLOSED);
    k->Close();
    rt->FillGeometry(g.Get(), use(c));
}

void Gfx::polyline(const std::vector<D2D1_POINT_2F>& p, Color stroke, float w, Color area, float base) {
    if (p.size() < 2) return;
    for (int pass = area ? 0 : 1; pass < 2; ++pass) {
        ComPtr<ID2D1PathGeometry> g;
        ComPtr<ID2D1GeometrySink> k;
        if (FAILED(shared.d2d->CreatePathGeometry(&g)) || FAILED(g->Open(&k))) return;
        if (pass == 0) {
            k->BeginFigure({p.front().x, base}, D2D1_FIGURE_BEGIN_FILLED);
            k->AddLines(p.data(), static_cast<UINT32>(p.size()));
            k->AddLine({p.back().x, base});
            k->EndFigure(D2D1_FIGURE_END_CLOSED);
        } else {
            k->BeginFigure(p.front(), D2D1_FIGURE_BEGIN_HOLLOW);
            k->AddLines(p.data() + 1, static_cast<UINT32>(p.size() - 1));
            k->EndFigure(D2D1_FIGURE_END_OPEN);
        }
        k->Close();
        if (pass == 0) rt->FillGeometry(g.Get(), use(area));
        else rt->DrawGeometry(g.Get(), use(stroke), w);
    }
}

void Gfx::shellIcon(const std::wstring& key, R r) {
    auto it = icons_.find(key);
    if (it == icons_.end()) {
        ComPtr<ID2D1Bitmap> bmp;
        std::wstring path = L"folder";
        DWORD attrs = FILE_ATTRIBUTE_DIRECTORY;
        UINT flags = SHGFI_SYSICONINDEX | SHGFI_USEFILEATTRIBUTES;
        if (key.rfind(L"file:", 0) == 0) {
            path = L"x." + key.substr(5);
            attrs = FILE_ATTRIBUTE_NORMAL;
        } else if (key.rfind(L"drive:", 0) == 0) {
            path = key.substr(6);
            flags = SHGFI_SYSICONINDEX;
        }
        SHFILEINFOW info{};
        ComPtr<IImageList> list;
        HICON h = nullptr;
        const float want = r.w * scale;
        if (SHGetFileInfoW(path.c_str(), attrs, &info, sizeof info, flags) &&
            SUCCEEDED(SHGetImageList(want > 20.5f ? SHIL_LARGE : SHIL_SMALL, IID_PPV_ARGS(&list))) &&
            SUCCEEDED(list->GetIcon(info.iIcon, ILD_TRANSPARENT, &h)) && h) {
            ComPtr<IWICBitmap> wb;
            ComPtr<IWICFormatConverter> conv;
            if (SUCCEEDED(shared.wic->CreateBitmapFromHICON(h, &wb)) && SUCCEEDED(shared.wic->CreateFormatConverter(&conv)) &&
                SUCCEEDED(conv->Initialize(wb.Get(), GUID_WICPixelFormat32bppPBGRA, WICBitmapDitherTypeNone, nullptr, 0,
                                           WICBitmapPaletteTypeCustom)))
                rt->CreateBitmapFromWicBitmap(conv.Get(), &bmp);
            DestroyIcon(h);
        }
        it = icons_.emplace(key, std::move(bmp)).first;
    }
    if (it->second) rt->DrawBitmap(it->second.Get(), rect(r), 1.0f, D2D1_BITMAP_INTERPOLATION_MODE_LINEAR);
}

ComPtr<ID2D1Bitmap> Gfx::bitmap(const u32* px, int w, int h) {
    ComPtr<ID2D1Bitmap> b;
    rt->CreateBitmap({static_cast<UINT32>(w), static_cast<UINT32>(h)}, px, static_cast<UINT32>(w) * 4,
                     D2D1::BitmapProperties(D2D1::PixelFormat(DXGI_FORMAT_B8G8R8A8_UNORM, D2D1_ALPHA_MODE_IGNORE)), &b);
    return b;
}

void Gfx::draw(ID2D1Bitmap* b, R r, bool exact) {
    rt->DrawBitmap(b, rect(r), 1.0f,
                   exact ? D2D1_BITMAP_INTERPOLATION_MODE_NEAREST_NEIGHBOR : D2D1_BITMAP_INTERPOLATION_MODE_LINEAR);
}

}  // namespace ui
