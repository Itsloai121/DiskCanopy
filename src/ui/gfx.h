// Thin Direct2D / DirectWrite layer. All coordinates are device-independent units.
#pragma once
#include "core/common.h"

#include <d2d1.h>
#include <dwrite.h>
#include <wincodec.h>
#include <wrl/client.h>

#include <cmath>
#include <unordered_map>

namespace ui {

using Microsoft::WRL::ComPtr;
using dc::u32;
using Color = u32;  // 0xAARRGGBB

struct R {
    float x = 0, y = 0, w = 0, h = 0;
    float right() const { return x + w; }
    float bottom() const { return y + h; }
    bool has(float px, float py) const { return px >= x && py >= y && px < x + w && py < y + h; }
    R inset(float dx, float dy) const { return {x + dx, y + dy, w - 2 * dx, h - 2 * dy}; }
};

enum class Font { Body, Small, Semi, Title, Big, Icon, IconSmall, IconBig, Count };
enum class Align { Left, Center, Right };

inline Color withAlpha(Color c, float a) { return (c & 0xFFFFFF) | (static_cast<u32>(a * 255.0f + 0.5f) << 24); }
Color mix(Color a, Color b, float t);
Color inkOn(Color background);  // black or white, whichever reads better

// Device-independent objects, shared by every target.
struct Shared {
    ComPtr<ID2D1Factory> d2d;
    ComPtr<IDWriteFactory> dwrite;
    ComPtr<IWICImagingFactory> wic;
    ComPtr<IDWriteTextFormat> fonts[static_cast<int>(Font::Count)];
    bool init();
};

class Gfx {
public:
    Gfx(Shared& s, ComPtr<ID2D1RenderTarget> rt, float scale);

    void fill(R r, Color c);
    void round(R r, float radius, Color c);
    void outline(R r, float radius, Color c, float width = 1);
    void line(float x0, float y0, float x1, float y1, Color c, float width = 1);
    void ellipse(float cx, float cy, float rad, Color c);
    void text(std::wstring_view s, R r, Color c, Font f = Font::Body, Align a = Align::Left);
    void icon(wchar_t glyph, R r, Color c, Font f = Font::Icon);
    float width(std::wstring_view s, Font f = Font::Body);
    void arc(float cx, float cy, float inner, float outer, float from, float sweep, Color c);  // radians, 0 = top
    void polyline(const std::vector<D2D1_POINT_2F>& pts, Color stroke, float width, Color area, float baseline);
    void clip(R r) { rt->PushAxisAlignedClip(rect(r), D2D1_ANTIALIAS_MODE_ALIASED); }
    void unclip() { rt->PopAxisAlignedClip(); }
    void shellIcon(const std::wstring& key, R r);  // "folder", "drive:C:\", "file:ext"
    ComPtr<ID2D1Bitmap> bitmap(const u32* pixels, int w, int h);
    void draw(ID2D1Bitmap* b, R r, bool exact);

    float snap(float v) const { return std::round(v * scale) / scale; }
    D2D1_RECT_F rect(R r) const { return {snap(r.x), snap(r.y), snap(r.x + r.w), snap(r.y + r.h)}; }

    Shared& shared;
    ComPtr<ID2D1RenderTarget> rt;
    float scale;

private:
    struct Laid {
        ComPtr<IDWriteTextLayout> layout;
        float width = 0;
    };
    Laid& lay(std::wstring_view s, Font f, Align a, float w, float h);
    ID2D1SolidColorBrush* use(Color c);
    ComPtr<ID2D1SolidColorBrush> brush_;
    std::unordered_map<std::wstring, ComPtr<ID2D1Bitmap>> icons_;
    std::unordered_map<std::wstring, Laid> texts_;  // shaping text is the slowest part of a frame
    std::wstring key_;
};

}  // namespace ui
