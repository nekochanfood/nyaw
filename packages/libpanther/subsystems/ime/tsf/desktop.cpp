// このアプリで変換した文字列を、ほかのアプリの入力欄へ出すテキスト サービス（TSF）。Windows で ../src/desktop/windows.rs が登録し、
// OS キーボードで変換している間だけ選択する。
//
// 変換も候補の表示もせず、キーも受け取らない。入力欄のあるスレッドごとに読み込まれ、メッセージ専用のウィンドウを1つ作って、
// アプリのウィンドウ（`kServer`）と `WM_COPYDATA` でやり取りする。権限の低いプロセスから高いプロセスへは、Windows が送らせない。
//
// `WM_COPYDATA` は送り手を確認できないので、次のようにして、アプリのほかからの要求を受けない。
// - 入力欄を通知するのは、登録したアプリの実行ファイル（`kHost`）のウィンドウだけにする（`Trusted`）。
// - 通知するときに、サービスごとに作った合言葉（`token_`）を渡す。アプリからの要求は、合言葉と入力欄の番号が今のものと同じときだけ
//   受け付ける。合言葉は、通知した先のアプリにしか渡らない。
//
// ほかの人のプロセスの中で動くので、受け取ったものは長さを確認してから使い、例外を外へ出さない。
//
// 番号とメッセージの形は ../src/desktop/windows.rs と揃え、変えたら両方の kProtocol を上げる（登録し直すまで使われない）。

#define UNICODE
#define NOMINMAX
#define WIN32_LEAN_AND_MEAN
#define __WRL_CLASSIC_COM_STRICT__
#include <windows.h>

#include <bcrypt.h>
#include <initguid.h>
#include <inputscope.h>
#include <msctf.h>
#include <ctfutb.h>
#include <olectl.h>
#include <wrl.h>

#include <algorithm>
#include <cstring>
#include <deque>
#include <string>
#include <vector>

using namespace Microsoft::WRL;

namespace {

// {6E1B3C52-0F0C-4B57-9E0A-5C6B0A7B8F21}
constexpr GUID kPlain = {0x6e1b3c52, 0x0f0c, 0x4b57, {0x9e, 0x0a, 0x5c, 0x6b, 0x0a, 0x7b, 0x8f, 0x21}};
// {6E1B3C53-0F0C-4B57-9E0A-5C6B0A7B8F21}
constexpr GUID kFocused = {0x6e1b3c53, 0x0f0c, 0x4b57, {0x9e, 0x0a, 0x5c, 0x6b, 0x0a, 0x7b, 0x8f, 0x21}};

// タスクバーの、入力モードのアイコン（GUID_LBI_INPUTMODE）。
constexpr GUID kInputMode = {0x2c77a81e, 0x41cc, 0x4178, {0xa3, 0xa7, 0x5f, 0x8a, 0x98, 0x75, 0x68, 0xe6}};

constexpr wchar_t kServer[] = L"PantherImeDesktop";
constexpr wchar_t kClient[] = L"PantherImeField";
constexpr wchar_t kSettings[] = L"Software\\Panther\\ImeDesktop";
constexpr wchar_t kPrevious[] = L"Previous";
constexpr wchar_t kLabel[] = L"Label";
// 登録したアプリの実行ファイル（管理者だけが書ける所に、登録するときに書く）。
constexpr wchar_t kRegistration[] = L"Software\\Classes\\CLSID\\{6E1B3C50-0F0C-4B57-9E0A-5C6B0A7B8F21}";
constexpr wchar_t kHost[] = L"Host";

// アプリへ送る WM_COPYDATA の種類。どれも合言葉（kTokenSize バイト）を含む。
constexpr ULONG_PTR kField = 1;      // DWORD[3]: 入力欄があるか、伏せる欄か、番号、続けて合言葉
constexpr ULONG_PTR kCancelled = 2;  // 合言葉: 変換中の文字列が、アプリによらず終わった
constexpr ULONG_PTR kDone = 3;       // 合言葉、DWORD: 確定を書き終えたか、書けなかった（要求の番号）
// アプリから届く WM_COPYDATA の種類。kPreedit と kCommit は、初めに Header を持つ。
constexpr ULONG_PTR kPreedit = 11;  // DWORD[2]: カーソル、区切りの数、DWORD[2] * 数: 長さ、選択中か、続けて文字列
constexpr ULONG_PTR kCommit = 12;   // 文字列
constexpr ULONG_PTR kAsk = 13;      // 入力欄を知らせ直す

constexpr UINT kWork = WM_APP + 1;
constexpr UINT kReport = WM_APP + 2;
constexpr UINT kFinished = WM_APP + 3;  // WPARAM: 書き終えた確定の要求の番号
constexpr UINT kRelabel = WM_APP + 4;   // アプリから届く: タスクバーに出す字（kLabel）が変わった
constexpr UINT kSendTimeout = 300;
constexpr size_t kTokenSize = 16;

HINSTANCE g_instance = nullptr;

struct Segment {
    DWORD length;
    DWORD focused;
};

// アプリからの要求の初め。
struct Header {
    BYTE token[kTokenSize];
    DWORD field;   // アプリが入れる先とした入力欄の番号（`kField` で通知したもの）
    DWORD serial;  // 要求の番号（確定を書き終えたら `kDone` で返す）
};

struct Work {
    // 入れる先の入力欄（アプリが知っている番号）。処理するまでに入力欄が変わっていたら、新しい欄には書かない。
    DWORD field = 0;
    DWORD serial = 0;
    bool commit = false;
    std::wstring text;
    std::vector<Segment> segments;
    LONG cursor = 0;
};

// 長さの同じ2つの合言葉が同じか。どこまで同じかで時間が変わらないように比べる。
bool Same(const BYTE* a, const BYTE* b) {
    BYTE differ = 0;
    for (size_t i = 0; i < kTokenSize; ++i) differ |= a[i] ^ b[i];
    return !differ;
}

bool Parse(const COPYDATASTRUCT& data, Header* header, Work* work) {
    const auto* bytes = static_cast<const BYTE*>(data.lpData);
    size_t left = data.cbData;
    if (left > 1 << 20 || (left && !bytes)) return false;
    if (left < sizeof(Header)) return false;
    memcpy(header, bytes, sizeof(Header));
    bytes += sizeof(Header);
    left -= sizeof(Header);
    work->field = header->field;
    work->serial = header->serial;
    if (data.dwData == kPreedit) {
        DWORD head[2];
        if (left < sizeof(head)) return false;
        memcpy(head, bytes, sizeof(head));
        bytes += sizeof(head);
        left -= sizeof(head);
        if (head[1] > left / sizeof(Segment)) return false;
        work->segments.resize(head[1]);
        const size_t size = head[1] * sizeof(Segment);
        if (size) memcpy(work->segments.data(), bytes, size);
        bytes += size;
        left -= size;
        // 区間の長さは、残りの字数から順に引く（足し合わせると、32ビットでは桁あふれして不正な長さを通しうる）。
        const size_t total = left / sizeof(wchar_t);
        size_t rest = total;
        for (const auto& segment : work->segments) {
            if (segment.length > rest) return false;
            rest -= segment.length;
        }
        if (rest || head[0] > total) return false;
        work->cursor = static_cast<LONG>(head[0]);
    } else {
        work->commit = true;
    }
    if (left % sizeof(wchar_t)) return false;
    work->text.resize(left / sizeof(wchar_t));
    if (left) memcpy(work->text.data(), bytes, left);
    return true;
}

// 入力欄を読み書きする処理1回分。
template <typename F>
class Edit : public RuntimeClass<RuntimeClassFlags<ClassicCom>, ITfEditSession> {
public:
    explicit Edit(F run) : run_(std::move(run)) {}
    STDMETHODIMP DoEditSession(TfEditCookie cookie) override {
        try {
            return run_(cookie);
        } catch (...) {
            return E_FAIL;
        }
    }

private:
    F run_;
};

class Attribute : public RuntimeClass<RuntimeClassFlags<ClassicCom>, ITfDisplayAttributeInfo> {
public:
    explicit Attribute(bool focused) : focused_(focused) {}
    STDMETHODIMP GetGUID(GUID* guid) override {
        if (!guid) return E_INVALIDARG;
        *guid = focused_ ? kFocused : kPlain;
        return S_OK;
    }
    STDMETHODIMP GetDescription(BSTR* text) override {
        if (!text) return E_INVALIDARG;
        *text = SysAllocString(focused_ ? L"Focused" : L"Composing");
        return *text ? S_OK : E_OUTOFMEMORY;
    }
    STDMETHODIMP GetAttributeInfo(TF_DISPLAYATTRIBUTE* info) override {
        if (!info) return E_INVALIDARG;
        *info = {};
        info->lsStyle = focused_ ? TF_LS_SOLID : TF_LS_DOT;
        info->fBoldLine = focused_;
        info->bAttr = focused_ ? TF_ATTR_TARGET_CONVERTED : TF_ATTR_INPUT;
        return S_OK;
    }
    STDMETHODIMP SetAttributeInfo(const TF_DISPLAYATTRIBUTE*) override { return E_NOTIMPL; }
    STDMETHODIMP Reset() override { return S_OK; }

private:
    bool focused_;
};

class Attributes : public RuntimeClass<RuntimeClassFlags<ClassicCom>, IEnumTfDisplayAttributeInfo> {
public:
    STDMETHODIMP Clone(IEnumTfDisplayAttributeInfo** out) override {
        if (!out) return E_INVALIDARG;
        auto copy = Make<Attributes>();
        if (!copy) return E_OUTOFMEMORY;
        copy->at_ = at_;
        *out = copy.Detach();
        return S_OK;
    }
    STDMETHODIMP Next(ULONG count, ITfDisplayAttributeInfo** out, ULONG* fetched) override {
        if (!out) return E_INVALIDARG;
        ULONG done = 0;
        for (; done < count && at_ < 2; ++done, ++at_) {
            auto info = Make<Attribute>(at_ == 1);
            if (!info) break;
            out[done] = info.Detach();
        }
        if (fetched) *fetched = done;
        return done == count ? S_OK : S_FALSE;
    }
    STDMETHODIMP Reset() override {
        at_ = 0;
        return S_OK;
    }
    STDMETHODIMP Skip(ULONG count) override {
        const ULONG left = 2 - at_;
        at_ += std::min(left, count);
        return count <= left ? S_OK : S_FALSE;
    }

private:
    ULONG at_ = 0;
};

// 入力欄の種類。アプリへもこの番号で通知する（`windows.rs` の `receive`）。
enum Kind : DWORD {
    kOpen = 0,
    kSecret = 1,   // パスワードなどの伏せる欄
    kPrivate = 2,  // 打った字を覚えないよう求める欄（ブラウザーのプライベートブラウズなど）
};

// 字 `text` を、1辺 `size` の透けたアイコンに描く。タスクバーが明るければ黒、暗ければ白で描く。
HICON DrawLabel(const std::wstring& text, int size, bool light, Kind kind) {
    const HDC dc = CreateCompatibleDC(nullptr);
    if (!dc) return nullptr;
    BITMAPINFO info = {};
    info.bmiHeader = {sizeof(BITMAPINFOHEADER), size, -size, 1, 32, BI_RGB, 0, 0, 0, 0, 0};
    DWORD* pixels = nullptr;
    const HBITMAP color = CreateDIBSection(dc, &info, DIB_RGB_COLORS, reinterpret_cast<void**>(&pixels), nullptr, 0);
    const std::vector<BYTE> clear(static_cast<size_t>((size + 15) / 16 * 2 * size));
    const HBITMAP mask = CreateBitmap(size, size, 1, 1, clear.data());
    HICON icon = nullptr;
    if (color && mask) {
        const HGDIOBJ bitmap = SelectObject(dc, color);
        const int length = static_cast<int>(text.size());
        const auto font = [](int height, const wchar_t* name = L"Segoe UI") {
            return CreateFontW(-height, 0, 0, 0, FW_SEMIBOLD, FALSE, FALSE, FALSE, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS,
                               CLIP_DEFAULT_PRECIS, ANTIALIASED_QUALITY, DEFAULT_PITCH, name);
        };
        // Windows のアイコンのフォントの南京錠。
        const auto lock = [&](int height, RECT area) {
            const HFONT icons = font(height, L"Segoe MDL2 Assets");
            const HGDIOBJ other = SelectObject(dc, icons);
            DrawTextW(dc, L"\uE72E", 1, &area, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOCLIP | DT_NOPREFIX);
            SelectObject(dc, other);
            DeleteObject(icons);
        };
        // 小さな南京錠を重ねるときは、字を左上に寄せる。
        const int room = kind == kPrivate ? size * 13 / 16 : size;
        int height = room * 7 / 8;
        HFONT face = font(height);
        const HGDIOBJ before = SelectObject(dc, face);
        SIZE extent = {};
        if (GetTextExtentPoint32W(dc, text.c_str(), length, &extent) && extent.cx > room) {
            const HFONT narrow = font(height * room / extent.cx);
            SelectObject(dc, narrow);
            DeleteObject(face);
            face = narrow;
        }
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, RGB(255, 255, 255));
        RECT area = {0, 0, room, room};
        if (kind == kSecret) {
            lock(height, area);
        } else {
            DrawTextW(dc, text.c_str(), length, &area, DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOCLIP | DT_NOPREFIX);
        }
        if (kind == kPrivate) {
            // 右下の字を消してから、小さく重ねる。
            const RECT corner = {size - size / 2, size - size * 9 / 16, size, size};
            FillRect(dc, &corner, static_cast<HBRUSH>(GetStockObject(BLACK_BRUSH)));
            lock(size / 2, corner);
        }
        GdiFlush();
        // 黒に白で描いた明るさを、そのまま不透明度にする。
        for (int i = 0; i < size * size; ++i) pixels[i] = (pixels[i] & 0xff) << 24 | (light ? 0 : 0xffffff);
        SelectObject(dc, before);
        SelectObject(dc, bitmap);
        DeleteObject(face);
        ICONINFO parts = {TRUE, 0, 0, mask, color};
        icon = CreateIconIndirect(&parts);
    }
    if (color) DeleteObject(color);
    if (mask) DeleteObject(mask);
    DeleteDC(dc);
    return icon;
}

// 選んでいるキーボードを表す字を、タスクバーの入力モードの所に出す。字はアプリが kLabel に書く。
class Indicator : public RuntimeClass<RuntimeClassFlags<ClassicCom>, ChainInterfaces<ITfLangBarItemButton, ITfLangBarItem>,
                                      ITfSource> {
public:
    explicit Indicator(REFCLSID service) : service_(service) { Read(); }

    // 字か配色が変わっていれば、再描画させる。
    void Refresh(Kind kind) {
        const bool changed = kind_ != kind;
        kind_ = kind;
        if ((Read() || changed) && sink_) sink_->OnUpdate(TF_LBI_ICON | TF_LBI_TEXT | TF_LBI_TOOLTIP);
    }

    STDMETHODIMP GetInfo(TF_LANGBARITEMINFO* info) override {
        if (!info) return E_INVALIDARG;
        *info = {service_, kInputMode, TF_LBI_STYLE_BTN_BUTTON | TF_LBI_STYLE_SHOWNINTRAY, 0, {}};
        wcsncpy_s(info->szDescription, text_.c_str(), _TRUNCATE);
        return S_OK;
    }
    STDMETHODIMP GetStatus(DWORD* status) override {
        if (!status) return E_INVALIDARG;
        *status = 0;
        return S_OK;
    }
    STDMETHODIMP Show(BOOL) override { return E_NOTIMPL; }
    STDMETHODIMP GetTooltipString(BSTR* text) override { return GetText(text); }
    STDMETHODIMP OnClick(TfLBIClick, POINT, const RECT*) override { return S_OK; }
    STDMETHODIMP InitMenu(ITfMenu*) override { return E_NOTIMPL; }
    STDMETHODIMP OnMenuSelect(UINT) override { return E_NOTIMPL; }
    STDMETHODIMP GetIcon(HICON* icon) override {
        if (!icon) return E_INVALIDARG;
        *icon = nullptr;
        if (text_.empty()) return E_FAIL;
        // 拡大に対応しないアプリの中でも、実際の画面の大きさで描く。
        const DPI_AWARENESS_CONTEXT before = SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_SYSTEM_AWARE);
        const int size = GetSystemMetrics(SM_CXSMICON);
        if (before) SetThreadDpiAwarenessContext(before);
        try {
            *icon = DrawLabel(text_, size, light_, kind_);
        } catch (...) {
        }
        return *icon ? S_OK : E_FAIL;
    }
    STDMETHODIMP GetText(BSTR* text) override {
        if (!text) return E_INVALIDARG;
        *text = SysAllocString(text_.c_str());
        return *text ? S_OK : E_OUTOFMEMORY;
    }

    STDMETHODIMP AdviseSink(REFIID iid, IUnknown* sink, DWORD* cookie) override {
        if (!sink || !cookie) return E_INVALIDARG;
        if (iid != __uuidof(ITfLangBarItemSink)) return CONNECT_E_CANNOTCONNECT;
        if (sink_) return CONNECT_E_ADVISELIMIT;
        if (FAILED(sink->QueryInterface(IID_PPV_ARGS(&sink_)))) return E_NOINTERFACE;
        *cookie = 1;
        return S_OK;
    }
    STDMETHODIMP UnadviseSink(DWORD cookie) override {
        if (cookie != 1 || !sink_) return CONNECT_E_NOCONNECTION;
        sink_.Reset();
        return S_OK;
    }

private:
    // 字と配色を再読み込みし、変わったかを返す。
    bool Read() {
        wchar_t text[8] = {};
        DWORD size = sizeof(text), light = 0, width = sizeof(light);
        // 長すぎるものは出さない。
        if (RegGetValueW(HKEY_CURRENT_USER, kSettings, kLabel, RRF_RT_REG_SZ, nullptr, text, &size) != ERROR_SUCCESS) *text = 0;
        RegGetValueW(HKEY_CURRENT_USER, L"Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize",
                     L"SystemUsesLightTheme", RRF_RT_REG_DWORD, nullptr, &light, &width);
        if (text_ == text && light_ == !!light) return false;
        text_ = text;
        light_ = !!light;
        return true;
    }

    const CLSID service_;
    std::wstring text_;
    bool light_ = false;
    Kind kind_ = kOpen;
    ComPtr<ITfLangBarItemSink> sink_;
};

bool Disabled(IUnknown* owner, REFGUID guid) {
    ComPtr<ITfCompartmentMgr> manager;
    ComPtr<ITfCompartment> compartment;
    VARIANT value;
    VariantInit(&value);
    if (!owner || FAILED(owner->QueryInterface(IID_PPV_ARGS(&manager))) ||
        FAILED(manager->GetCompartment(guid, &compartment)) || compartment->GetValue(&value) != S_OK) {
        return false;
    }
    const bool on = value.vt == VT_I4 && value.lVal != 0;
    VariantClear(&value);
    return on;
}

// ストアのアプリなどの、隔離されたプロセスか。アプリへ WM_COPYDATA が届かないので、何もしない（キーのまま送らせる）。
bool Isolated() {
    HANDLE token = nullptr;
    DWORD isolated = 0, size = 0;
    if (!OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &token)) return true;
    const bool ok = GetTokenInformation(token, TokenIsAppContainer, &isolated, sizeof(isolated), &size);
    CloseHandle(token);
    return !ok || isolated;
}

// プロセスの整合性レベル（権限の高さ）。分からなければ `unknown`。
DWORD Integrity(HANDLE process, DWORD unknown) {
    HANDLE token = nullptr;
    alignas(TOKEN_MANDATORY_LABEL) BYTE bytes[sizeof(TOKEN_MANDATORY_LABEL) + SECURITY_MAX_SID_SIZE];
    DWORD size = 0;
    if (!process || !OpenProcessToken(process, TOKEN_QUERY, &token)) return unknown;
    const bool ok = GetTokenInformation(token, TokenIntegrityLevel, bytes, sizeof(bytes), &size);
    CloseHandle(token);
    if (!ok) return unknown;
    const PSID sid = reinterpret_cast<const TOKEN_MANDATORY_LABEL*>(bytes)->Label.Sid;
    return *GetSidSubAuthority(sid, *GetSidSubAuthorityCount(sid) - 1);
}

// `server` が、登録したアプリの実行ファイルのウィンドウか。同じ名前のウィンドウを作ったほかのプログラムに、入力欄と合言葉を渡さない。
bool Trusted(HWND server) {
    wchar_t expected[2048];
    DWORD size = sizeof(expected);
    if (RegGetValueW(HKEY_LOCAL_MACHINE, kRegistration, kHost, RRF_RT_REG_SZ, nullptr, expected, &size) != ERROR_SUCCESS) {
        return false;
    }
    DWORD id = 0;
    if (!GetWindowThreadProcessId(server, &id) || !id) return false;
    const HANDLE process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, id);
    if (!process) return false;
    wchar_t actual[2048];
    DWORD length = ARRAYSIZE(actual);
    const bool named = QueryFullProcessImageNameW(process, 0, actual, &length);
    CloseHandle(process);
    return named && CompareStringOrdinal(actual, -1, expected, -1, TRUE) == CSTR_EQUAL;
}

// このプロセスの権限が `server` のアプリより高いか。高ければアプリからの文字列が届かないので、入力欄を知らせない。
bool Above(HWND server) {
    DWORD id = 0;
    GetWindowThreadProcessId(server, &id);
    const HANDLE process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, FALSE, id);
    const DWORD theirs = Integrity(process, 0);
    if (process) CloseHandle(process);
    return Integrity(GetCurrentProcess(), MAXDWORD) > theirs;
}

// アプリが選択する前のキーボードに戻す。アプリが選択したまま終わってしまったとき（強制終了など）に、入力欄の側で戻す。
void RestorePrevious() {
    TF_INPUTPROCESSORPROFILE previous = {};
    BYTE bytes[2 * sizeof(DWORD) + 2 * sizeof(GUID) + sizeof(UINT64)] = {};
    DWORD size = sizeof(bytes);
    ComPtr<ITfInputProcessorProfileMgr> manager;
    if (RegGetValueW(HKEY_CURRENT_USER, kSettings, kPrevious, RRF_RT_REG_BINARY, nullptr, bytes, &size) != ERROR_SUCCESS ||
        size != sizeof(bytes) ||
        FAILED(CoCreateInstance(CLSID_TF_InputProcessorProfiles, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&manager)))) {
        return;
    }
    DWORD head[2];
    UINT64 layout;
    const BYTE* at = bytes;
    const auto read = [&at](void* to, size_t count) {
        memcpy(to, at, count);
        at += count;
    };
    read(head, sizeof(head));
    read(&previous.clsid, sizeof(GUID));
    read(&previous.guidProfile, sizeof(GUID));
    read(&layout, sizeof(layout));
    manager->ActivateProfile(head[0], static_cast<LANGID>(head[1]), previous.clsid, previous.guidProfile,
                             reinterpret_cast<HKL>(static_cast<UINT_PTR>(layout)),
                             TF_IPPMF_FORSESSION | TF_IPPMF_DONTCARECURRENTINPUTLANGUAGE);
}

}  // namespace

// {6E1B3C50-0F0C-4B57-9E0A-5C6B0A7B8F21}
class __declspec(uuid("6E1B3C50-0F0C-4B57-9E0A-5C6B0A7B8F21")) Service
    : public RuntimeClass<RuntimeClassFlags<ClassicCom>, ChainInterfaces<ITfTextInputProcessorEx, ITfTextInputProcessor>,
                          ITfThreadMgrEventSink, ITfThreadFocusSink, ITfCompositionSink, ITfDisplayAttributeProvider> {
public:
    STDMETHODIMP Activate(ITfThreadMgr* threads, TfClientId client) override { return ActivateEx(threads, client, 0); }

    STDMETHODIMP ActivateEx(ITfThreadMgr* threads, TfClientId client, DWORD flags) override {
        // ログオンの画面など、保護されたデスクトップでは何もしない。
        if (!threads || (flags & TF_TMAE_SECUREMODE) || Isolated()) return S_OK;
        // 合言葉を作れなければ、何もしない（キーのまま送らせる）。
        if (!BCRYPT_SUCCESS(BCryptGenRandom(nullptr, token_, sizeof(token_), BCRYPT_USE_SYSTEM_PREFERRED_RNG))) return S_OK;
        threads_ = threads;
        client_ = client;
        ComPtr<ITfSource> source;
        if (SUCCEEDED(threads_.As(&source))) {
            source->AdviseSink(__uuidof(ITfThreadMgrEventSink), static_cast<ITfThreadMgrEventSink*>(this), &events_);
            source->AdviseSink(__uuidof(ITfThreadFocusSink), static_cast<ITfThreadFocusSink*>(this), &focus_);
        }
        ComPtr<ITfCategoryMgr> categories;
        if (SUCCEEDED(CoCreateInstance(CLSID_TF_CategoryMgr, nullptr, CLSCTX_INPROC_SERVER, IID_PPV_ARGS(&categories)))) {
            categories->RegisterGUID(kPlain, &plain_);
            categories->RegisterGUID(kFocused, &focused_);
        }
        WNDCLASSW type = {};
        type.lpfnWndProc = Procedure;
        type.hInstance = g_instance;
        type.lpszClassName = kClient;
        RegisterClassW(&type);
        window_ = CreateWindowExW(0, kClient, nullptr, 0, 0, 0, 0, 0, HWND_MESSAGE, nullptr, g_instance, this);
        if (!window_) {
            Deactivate();
            return E_FAIL;
        }
        ComPtr<ITfLangBarItemMgr> bar;
        indicator_ = Make<Indicator>(__uuidof(Service));
        if (indicator_ && (FAILED(threads_.As(&bar)) || FAILED(bar->AddItem(indicator_.Get())))) indicator_.Reset();
        BOOL here = FALSE;
        threads_->IsThreadFocus(&here);
        active_ = here;
        Later();
        return S_OK;
    }

    STDMETHODIMP Deactivate() override {
        if (!threads_) return S_OK;
        Finish();
        Tell(false, kOpen);
        ComPtr<ITfSource> source;
        if (SUCCEEDED(threads_.As(&source))) {
            if (events_ != TF_INVALID_COOKIE) source->UnadviseSink(events_);
            if (focus_ != TF_INVALID_COOKIE) source->UnadviseSink(focus_);
        }
        events_ = focus_ = TF_INVALID_COOKIE;
        ComPtr<ITfLangBarItemMgr> bar;
        if (indicator_ && SUCCEEDED(threads_.As(&bar))) bar->RemoveItem(indicator_.Get());
        indicator_.Reset();
        if (window_) DestroyWindow(window_);
        window_ = nullptr;
        threads_.Reset();
        return S_OK;
    }

    STDMETHODIMP OnInitDocumentMgr(ITfDocumentMgr*) override { return S_OK; }
    STDMETHODIMP OnUninitDocumentMgr(ITfDocumentMgr*) override { return S_OK; }
    STDMETHODIMP OnSetFocus(ITfDocumentMgr*, ITfDocumentMgr*) override {
        ++field_;
        Later();
        return S_OK;
    }
    STDMETHODIMP OnPushContext(ITfContext* context) override {
        Restacked(context);
        return S_OK;
    }
    STDMETHODIMP OnPopContext(ITfContext* context) override {
        Restacked(context);
        return S_OK;
    }

    // フォーカスのある文書で書く先（スタックの先頭のコンテキスト）が変われば、同じ文書でも別の入力欄とみなす。
    void Restacked(ITfContext* context) {
        ComPtr<ITfDocumentMgr> document;
        ComPtr<ITfDocumentMgr> focused;
        if (context && threads_ && SUCCEEDED(context->GetDocumentMgr(&document)) && threads_->GetFocus(&focused) == S_OK &&
            document && document.Get() == focused.Get()) {
            ++field_;
            Later();
        }
    }

    STDMETHODIMP OnSetThreadFocus() override {
        active_ = true;
        Later();
        return S_OK;
    }
    STDMETHODIMP OnKillThreadFocus() override {
        active_ = false;
        Report();
        return S_OK;
    }

    // 入力欄の側が変換を終わらせた（ほかの所を押した、物理キーボードで打ったなど）。出していた字は、入力欄に残る。
    STDMETHODIMP OnCompositionTerminated(TfEditCookie, ITfComposition*) override {
        composition_.Reset();
        context_.Reset();
        Send(kCancelled, token_, sizeof(token_));
        return S_OK;
    }

    STDMETHODIMP EnumDisplayAttributeInfo(IEnumTfDisplayAttributeInfo** out) override {
        if (!out) return E_INVALIDARG;
        *out = Make<Attributes>().Detach();
        return *out ? S_OK : E_OUTOFMEMORY;
    }
    STDMETHODIMP GetDisplayAttributeInfo(REFGUID guid, ITfDisplayAttributeInfo** out) override {
        if (!out) return E_INVALIDARG;
        *out = nullptr;
        if (guid != kPlain && guid != kFocused) return E_INVALIDARG;
        *out = Make<Attribute>(guid == kFocused).Detach();
        return *out ? S_OK : E_OUTOFMEMORY;
    }

private:
    static LRESULT CALLBACK Procedure(HWND window, UINT message, WPARAM wparam, LPARAM lparam) {
        if (message == WM_NCCREATE) {
            const auto* create = reinterpret_cast<const CREATESTRUCTW*>(lparam);
            SetWindowLongPtrW(window, GWLP_USERDATA, reinterpret_cast<LONG_PTR>(create->lpCreateParams));
        }
        // 処理の途中で Deactivate されても、終わるまで消えないようにする。
        ComPtr<Service> self = reinterpret_cast<Service*>(GetWindowLongPtrW(window, GWLP_USERDATA));
        if (self) {
            try {
                switch (message) {
                    case WM_COPYDATA:
                        return self->Receive(*reinterpret_cast<const COPYDATASTRUCT*>(lparam));
                    case kWork:
                        self->Run();
                        return 0;
                    case kReport:
                        self->waiting_ = false;
                        self->Report();
                        return 0;
                    case kFinished:
                        self->Done(static_cast<DWORD>(wparam));
                        return 0;
                    case kRelabel:
                        if (self->indicator_) self->indicator_->Refresh(static_cast<Kind>(self->last_[1]));
                        return 0;
                    case WM_TIMER:
                        self->Watch();
                        return 0;
                    case WM_NCDESTROY:
                        SetWindowLongPtrW(window, GWLP_USERDATA, 0);
                        break;
                }
            } catch (...) {
                return 0;
            }
        }
        return DefWindowProcW(window, message, wparam, lparam);
    }

    // 送り手を待たせたまま入力欄を書き換えると、入力欄の側の COM の呼び出しが失敗することがある。列に入れて、後で処理する。
    // 届いたメッセージはキーの入力より先に処理されるので、続けて打たれたキーとの順は変わらない。
    LRESULT Receive(const COPYDATASTRUCT& data) {
        if (data.dwData == kAsk) {
            told_ = false;
            Later();
            // 通知し直す予定を立てられなかったら断り、アプリに再要求させる。
            return waiting_ ? TRUE : FALSE;
        }
        Header header;
        Work work;
        if ((data.dwData != kPreedit && data.dwData != kCommit) || !Parse(data, &header, &work)) return FALSE;
        if (!Same(header.token, token_)) {
            // アプリが知っている合言葉が、ほかのものに置き換えられたかもしれない。知らせ直す。
            told_ = false;
            Later();
            return FALSE;
        }
        // アプリが見ている入力欄と、今の入力欄が違う（通知する前にフォーカスが移った）。
        if (work.field != field_) return FALSE;
        work_.push_back(std::move(work));
        if (PostMessageW(window_, kWork, 0, 0)) return TRUE;
        // 断った要求は、先に受けた要求と一緒に処理しない。
        work_.pop_back();
        return FALSE;
    }

    void Run() {
        while (!work_.empty()) {
            const Work work = std::move(work_.front());
            work_.pop_front();
            if (work.field != field_) {
                Finished(work);
                continue;
            }
            ComPtr<ITfContext> context = composition_ ? context_ : Focused();
            if (Accepts(context.Get()) && KindOf(context.Get()) == kSecret && Refuses(work)) {
                Finished(work);
                continue;
            }
            // 入力欄に書けなかった確定は、キーで打つ。前面がこのスレッドのウィンドウでなければ、別のアプリに届くので打たない。
            if (!Write(work, context)) {
                if (work.commit && Foreground()) Type(work.text);
                Finished(work);
            }
        }
    }

    // 伏せる欄に書かないなら、出していた変換中の文字列を消して `true` を返す。通知した後に伏せる欄になっていたら、変換中の文字列も確定した
    // 文字列も書かない。伏せる欄と通知してあれば、確定は変換を通していない字なので書く。
    bool Refuses(const Work& work) {
        const bool known = last_[0] && last_[1] == kSecret && last_[2] == field_;
        if (known && work.commit) return false;
        Leave();
        if (!known) {
            // 別の入力欄とみなし、通知する前に要求された残りの要求も書かない。
            ++field_;
            Later();
        }
        return true;
    }

    // 確定を書き終えたか、書けなかったか、書かないことにした。アプリは、それまで続けて打たれたキーを待たせている。編集の途中で
    // アプリへ送らないよう、後で通知する。
    void Finished(const Work& work) {
        if (!work.commit) return;
        if (!window_ || !PostMessageW(window_, kFinished, work.serial, 0)) Done(work.serial);
    }

    bool Session(ITfContext* context, DWORD flags, ITfEditSession* edit) {
        HRESULT result = E_FAIL;
        return edit && SUCCEEDED(context->RequestEditSession(client_, edit, flags, &result)) && SUCCEEDED(result);
    }

    ComPtr<ITfContext> Focused() {
        ComPtr<ITfDocumentMgr> document;
        ComPtr<ITfContext> context;
        if (!threads_ || threads_->GetFocus(&document) != S_OK || !document) return nullptr;
        document->GetTop(&context);
        return context;
    }

    // 文字を入れられる入力欄か。画面の操作だけを受けるウィンドウでは、キーのまま送らせる。
    bool Accepts(ITfContext* context) {
        TF_STATUS status = {};
        return context && !Disabled(context, GUID_COMPARTMENT_EMPTYCONTEXT) &&
               !Disabled(context, GUID_COMPARTMENT_KEYBOARD_DISABLED) &&
               !Disabled(threads_.Get(), GUID_COMPARTMENT_KEYBOARD_DISABLED) &&
               !(SUCCEEDED(context->GetStatus(&status)) && (status.dwDynamicFlags & TF_SD_READONLY));
    }

    // 伏せる欄か。入力スコープを読めなかったときは、伏せる欄として扱う（伏せる欄の字を変換エンジンに渡さない）。入力スコープが
    // 無い欄は、伏せない。
    Kind KindOf(ITfContext* context) {
        Kind kind = kSecret;
        auto edit = [&kind, context](TfEditCookie cookie) -> HRESULT {
            kind = KindAt(cookie, context);
            return S_OK;
        };
        if (!Session(context, TF_ES_SYNC | TF_ES_READ, Make<Edit<decltype(edit)>>(edit).Get())) return kSecret;
        return kind;
    }

    // Windows の編集コントロールなら、字を伏せるかを `hides` に入れて `true` を返す。ほかの種類のウィンドウは確認できない。
    static bool Control(HWND window, bool* hides) {
        wchar_t name[64] = {};
        if (!window || !RealGetWindowClassW(window, name, ARRAYSIZE(name))) return false;
        _wcslwr_s(name);
        if (wcscmp(name, L"edit") != 0 && !wcsstr(name, L"richedit")) return false;
        *hides = (GetWindowLongPtrW(window, GWL_STYLE) & ES_PASSWORD) || SendMessageW(window, EM_GETPASSWORDCHAR, 0, 0);
        return true;
    }

    // 入力欄を読み書きしている間に確認する。
    static Kind KindAt(TfEditCookie cookie, ITfContext* context) {
        TF_SELECTION selection = {};
        ULONG count = 0;
        ComPtr<ITfReadOnlyProperty> property;
        if (context->GetSelection(cookie, TF_DEFAULT_SELECTION, 1, &selection, &count) != S_OK || !count) return kSecret;
        ComPtr<ITfRange> range;
        range.Attach(selection.range);
        if (FAILED(context->GetAppProperty(GUID_PROP_INPUTSCOPE, &property)) || !property) return kSecret;
        Kind kind = kSecret;
        VARIANT held;
        VariantInit(&held);
        const HRESULT got = property->GetValue(cookie, range.Get(), &held);
        if (got == S_FALSE || (got == S_OK && held.vt == VT_EMPTY)) {
            kind = kOpen;
        } else if (got == S_OK && held.vt == VT_UNKNOWN && held.punkVal) {
            ComPtr<ITfInputScope> scope;
            InputScope* scopes = nullptr;
            UINT length = 0;
            if (SUCCEEDED(held.punkVal->QueryInterface(IID_PPV_ARGS(&scope))) &&
                SUCCEEDED(scope->GetInputScopes(&scopes, &length))) {
                kind = kOpen;
                for (UINT i = 0; i < length; ++i) {
                    if (scopes[i] == IS_PASSWORD || scopes[i] == IS_NUMERIC_PASSWORD || scopes[i] == IS_NUMERIC_PIN ||
                        scopes[i] == IS_ALPHANUMERIC_PIN) {
                        kind = kSecret;
                    } else if (scopes[i] == IS_PRIVATE && kind != kSecret) {
                        kind = kPrivate;
                    }
                }
                CoTaskMemFree(scopes);
            }
        } else if (FAILED(got)) {
            // Windows 11のメモ帳の RichEdit は、種類を付けていないとエラーを返す。
            bool hides = false;
            if (Control(GetFocus(), &hides) && !hides) kind = kOpen;
        }
        VariantClear(&held);
        return kind;
    }

    // 書くことを頼めたか。頼めたときは、書き終えたときに Finished を呼ぶ。
    bool Write(const Work& work, const ComPtr<ITfContext>& context) {
        if (!Accepts(context.Get())) return false;
        const DWORD order = ++order_;
        if (!composition_ && work.text.empty()) {
            Finished(work);
            return true;
        }
        ComPtr<Service> self = this;
        // すぐに書けない入力欄では、書けるようになってから書かれる（非同期）。書けたかは書くときに分かるので、書けなかったときの
        // クリーンアップもそこで行う。ここで `false` を返すのは、書くことを要求できなかったときだけにする。
        auto edit = [self, context, work, order](TfEditCookie cookie) {
            HRESULT result = E_FAIL;
            // 待つ間に入力欄が変わっていたら、新しい欄には書かない。待つ間に次の要求が来ていたら、古い変換中の文字列は出さない。
            // 待つ間に伏せる欄になっていたら書かない。
            if (work.field == self->field_ && (work.commit || order == self->order_) &&
                !(KindAt(cookie, context.Get()) == kSecret && self->Refuses(work))) {
                result = self->Replace(cookie, context.Get(), work);
                if (FAILED(result)) self->Failed(cookie, work);
            }
            self->Finished(work);
            return result;
        };
        auto session = Make<Edit<decltype(edit)>>(edit);
        if (!session) return false;
        // まず、すぐに書く。この処理はキーの入力より先に行うので、すぐに書ければ、続けて打たれたキーより先に入る。すぐに書かせない
        // 入力欄でだけ、書けるようになってから書かせる（そのときは、続けて打たれたキーが先に届くことがある）。
        HRESULT result = E_FAIL;
        if (SUCCEEDED(context->RequestEditSession(client_, session.Get(), TF_ES_SYNC | TF_ES_READWRITE, &result)) &&
            result != TF_E_SYNCHRONOUS) {
            return true;
        }
        return SUCCEEDED(context->RequestEditSession(client_, session.Get(), TF_ES_ASYNC | TF_ES_READWRITE, &result));
    }

    // 書けなかった。始めた変換は、字を消してから終え、後の書き込みに残さない。確定だった字は、前面がこのスレッドのウィンドウの
    // ときだけキーで打つ（書けなかったので、二重には入らない）。
    void Failed(TfEditCookie cookie, const Work& work) {
        if (composition_) {
            ComPtr<ITfComposition> done;
            done.Swap(composition_);
            context_.Reset();
            ComPtr<ITfRange> range;
            if (SUCCEEDED(done->GetRange(&range))) range->SetText(cookie, 0, L"", 0);
            done->EndComposition(cookie);
            if (!work.commit) Send(kCancelled, token_, sizeof(token_));
        }
        if (work.commit && Foreground()) Type(work.text);
    }

    HRESULT Replace(TfEditCookie cookie, ITfContext* context, const Work& work) {
        ComPtr<ITfRange> range;
        HRESULT result;
        if (!composition_) {
            ComPtr<ITfInsertAtSelection> insert;
            ComPtr<ITfContextComposition> start;
            if (FAILED(result = context->QueryInterface(IID_PPV_ARGS(&insert))) ||
                FAILED(result = insert->InsertTextAtSelection(cookie, TF_IAS_QUERYONLY, nullptr, 0, &range)) ||
                FAILED(result = context->QueryInterface(IID_PPV_ARGS(&start))) ||
                FAILED(result = start->StartComposition(cookie, range.Get(), this, &composition_))) {
                return result;
            }
            if (!composition_) return E_FAIL;
            context_ = context;
            range.Reset();
        }
        if (FAILED(result = composition_->GetRange(&range)) ||
            FAILED(result = range->SetText(cookie, 0, work.text.data(), static_cast<LONG>(work.text.size())))) {
            return result;
        }
        const bool ends = work.commit || work.text.empty();
        ComPtr<ITfProperty> attributes;
        if (SUCCEEDED(context->GetProperty(GUID_PROP_ATTRIBUTE, &attributes))) {
            if (ends) attributes->Clear(cookie, range.Get());
            LONG start = 0;
            for (const auto& segment : work.segments) {
                const LONG end = start + static_cast<LONG>(segment.length);
                ComPtr<ITfRange> part = Part(cookie, range.Get(), start, end);
                VARIANT style;
                style.vt = VT_I4;
                style.lVal = static_cast<LONG>(segment.focused ? focused_ : plain_);
                if (part && !ends) attributes->SetValue(cookie, part.Get(), &style);
                start = end;
            }
        }
        const LONG at = work.commit ? static_cast<LONG>(work.text.size()) : work.cursor;
        if (ComPtr<ITfRange> caret = Part(cookie, range.Get(), at, at)) {
            TF_SELECTION selection = {caret.Get(), {TF_AE_NONE, FALSE}};
            context->SetSelection(cookie, 1, &selection);
        }
        if (ends) {
            // 終わったことが OnCompositionTerminated で届いても、取り消しとして知らせない。
            ComPtr<ITfComposition> done;
            done.Swap(composition_);
            context_.Reset();
            done->EndComposition(cookie);
        }
        return S_OK;
    }

    static ComPtr<ITfRange> Part(TfEditCookie cookie, ITfRange* range, LONG start, LONG end) {
        ComPtr<ITfRange> part;
        LONG moved = 0;
        if (FAILED(range->Clone(&part)) || FAILED(part->Collapse(cookie, TF_ANCHOR_START)) ||
            FAILED(part->ShiftEnd(cookie, end, &moved, nullptr)) || FAILED(part->ShiftStart(cookie, start, &moved, nullptr))) {
            return nullptr;
        }
        return part;
    }

    // 前面のウィンドウが、このスレッドのものか（キーで打つと、そのウィンドウに届く）。
    static bool Foreground() {
        const HWND window = GetForegroundWindow();
        return window && GetWindowThreadProcessId(window, nullptr) == GetCurrentThreadId();
    }

    // TSF で書けない入力欄（伏せる欄など）へは、キーの入力として入れる。
    static void Type(const std::wstring& text) {
        std::vector<INPUT> inputs;
        for (const wchar_t unit : text) {
            INPUT input = {};
            input.type = INPUT_KEYBOARD;
            input.ki.wScan = unit;
            input.ki.dwFlags = KEYEVENTF_UNICODE;
            inputs.push_back(input);
            input.ki.dwFlags |= KEYEVENTF_KEYUP;
            inputs.push_back(input);
        }
        if (!inputs.empty()) SendInput(static_cast<UINT>(inputs.size()), inputs.data(), sizeof(INPUT));
    }

    // 入力欄を離れた。出していた変換中の文字列を消して変換を終える。取り消しとしては通知しない（アプリは変換を続け、次の入力欄に
    // 出し直す。離れたことは `Tell` で通知する）。
    void Leave() {
        if (!composition_) return;
        ComPtr<ITfComposition> done;
        ComPtr<ITfContext> context;
        done.Swap(composition_);
        context.Swap(context_);
        auto edit = [done](TfEditCookie cookie) -> HRESULT {
            ComPtr<ITfRange> range;
            if (SUCCEEDED(done->GetRange(&range))) range->SetText(cookie, 0, L"", 0);
            return done->EndComposition(cookie);
        };
        Session(context.Get(), TF_ES_ASYNCDONTCARE | TF_ES_READWRITE, Make<Edit<decltype(edit)>>(edit).Get());
    }

    // 変換中の文字列を残したまま、変換を終える。
    void Finish() {
        if (!composition_) return;
        ComPtr<ITfComposition> done;
        ComPtr<ITfContext> context;
        done.Swap(composition_);
        context.Swap(context_);
        auto edit = [done, context](TfEditCookie cookie) -> HRESULT {
            ComPtr<ITfRange> range;
            ComPtr<ITfProperty> attributes;
            if (SUCCEEDED(done->GetRange(&range)) && SUCCEEDED(context->GetProperty(GUID_PROP_ATTRIBUTE, &attributes))) {
                attributes->Clear(cookie, range.Get());
            }
            return done->EndComposition(cookie);
        };
        Session(context.Get(), TF_ES_ASYNCDONTCARE | TF_ES_READWRITE, Make<Edit<decltype(edit)>>(edit).Get());
        Send(kCancelled, token_, sizeof(token_));
    }

    void Later() {
        if (!waiting_ && window_) waiting_ = PostMessageW(window_, kReport, 0, 0);
    }

    // 今の入力欄を、変わっていればアプリに通知する。
    void Report() {
        if (!window_) return;
        ComPtr<ITfContext> context = active_ ? Focused() : nullptr;
        if (composition_ && context != context_) Leave();
        const HWND server = Server();
        if (active_) {
            SetTimer(window_, 1, 1000, nullptr);
            if (!server) RestorePrevious();
        } else {
            KillTimer(window_, 1);
        }
        // Windows のパスワードのコントロールは IME を止めているが、伏せる欄として通知する。
        bool hides = false;
        const bool password = active_ && Control(GetFocus(), &hides) && hides;
        const bool accepts = server && (password || Accepts(context.Get())) && !Above(server);
        const Kind kind = !accepts ? kOpen : password ? kSecret : KindOf(context.Get());
        if (active_ && indicator_) indicator_->Refresh(kind);
        // 入力欄の種類が変わったら、別の入力欄とみなす（通知する前に要求された、変換した字を書かない）。
        if (accepts && last_[0] && last_[2] == field_ && last_[1] != kind) ++field_;
        Tell(accepts, kind);
    }

    void Watch() {
        if (!active_) return;
        if (!Server()) {
            Finish();
            RestorePrevious();
        } else if (!told_) {
            // アプリが応答しなかった。届くまで知らせ直す。
            Later();
        }
    }

    void Tell(bool present, Kind kind) {
        const DWORD field[3] = {present, kind, field_};
        if (told_ && !memcmp(field, last_, sizeof(field))) return;
        // 一度も通知していない欄を離れたことは、通知しない。
        const bool skip = !told_ && !present && !active_;
        memcpy(last_, field, sizeof(field));
        BYTE message[sizeof(field) + kTokenSize];
        memcpy(message, field, sizeof(field));
        memcpy(message + sizeof(field), token_, kTokenSize);
        told_ = skip || Send(kField, message, sizeof(message));
    }

    // 確定の要求 `serial` を書き終えた（か書けなかった）と通知する。
    void Done(DWORD serial) {
        BYTE message[kTokenSize + sizeof(DWORD)];
        memcpy(message, token_, kTokenSize);
        memcpy(message + kTokenSize, &serial, sizeof(serial));
        Send(kDone, message, sizeof(message));
    }

    // 登録したアプリのウィンドウ。同じ名前のほかのウィンドウは使わない。
    static HWND Server() {
        HWND window = nullptr;
        while ((window = FindWindowExW(HWND_MESSAGE, window, kServer, nullptr))) {
            if (Trusted(window)) return window;
        }
        return nullptr;
    }

    bool Send(ULONG_PTR kind, const void* bytes, DWORD size) {
        const HWND server = Server();
        if (!server || !window_) return false;
        COPYDATASTRUCT data = {kind, size, const_cast<void*>(bytes)};
        DWORD_PTR result = 0;
        return SendMessageTimeoutW(server, WM_COPYDATA, reinterpret_cast<WPARAM>(window_), reinterpret_cast<LPARAM>(&data),
                                   SMTO_ABORTIFHUNG, kSendTimeout, &result) &&
               result;
    }

    ComPtr<ITfThreadMgr> threads_;
    TfClientId client_ = TF_CLIENTID_NULL;
    DWORD events_ = TF_INVALID_COOKIE, focus_ = TF_INVALID_COOKIE;
    TfGuidAtom plain_ = TF_INVALID_GUIDATOM, focused_ = TF_INVALID_GUIDATOM;
    HWND window_ = nullptr;
    ComPtr<Indicator> indicator_;
    ComPtr<ITfComposition> composition_;
    ComPtr<ITfContext> context_;  // composition_ のある入力欄
    std::deque<Work> work_;
    bool active_ = false;   // このスレッドにフォーカスがある
    bool waiting_ = false;  // kReport を送った
    bool told_ = false;     // `last_` をアプリに通知した
    DWORD field_ = 0;
    DWORD order_ = 0;  // 最後に書くことを要求した処理（`Write`）の番号
    DWORD last_[3] = {};
    BYTE token_[kTokenSize] = {};  // 入力欄を通知したアプリにだけ渡す合言葉
};

CoCreatableClass(Service);

STDAPI DllGetClassObject(REFCLSID clsid, REFIID iid, void** out) { return Module<InProc>::GetModule().GetClassObject(clsid, iid, out); }

STDAPI DllCanUnloadNow() { return Module<InProc>::GetModule().Terminate() ? S_OK : S_FALSE; }

BOOL APIENTRY DllMain(HINSTANCE instance, DWORD reason, void* reserved) {
    if (reason == DLL_PROCESS_ATTACH) {
        g_instance = instance;
        DisableThreadLibraryCalls(instance);
    } else if (reason == DLL_PROCESS_DETACH && !reserved) {
        UnregisterClassW(kClient, instance);
    }
    return TRUE;
}
