// ユーザーのデスクトップの fcitx5 に読み込ませるアドオン。このアプリが変換した文字列を、フォーカスのある入力欄に出す。
//
// 変換はしない。アプリから受け取った変換中の文字列を入力欄に下線付きで出し、確定した文字列を入れるだけである。候補は
// 受け取らない（アプリのキーボードに出る）。ユーザーが選んでいる入力メソッドは切り替えないので、物理キーボードの入力は
// 変わらず、アプリが落ちても、使えない入力メソッドが選ばれたまま残ることはない。
//
// fcitx5 の D-Bus の接続に、パス `/panther/desktop`、インターフェース `panther.Desktop5` で次を公開する。
//
// - `Claim() -> s`: アドオンを使う。最初に要求した接続だけが使え、その接続が切れるまで、ほかの接続には空の文字列を返す。使える
//   接続には合言葉を返す（同じ接続が再要求すれば、同じ合言葉）。ほかのメソッドは、使える接続から合言葉を付けて呼んだときだけ働く。
//   同じユーザーのほかのプログラムが、入力欄に文字を入れたり、入力欄の様子を知ったりしないようにする。
// - `Preedit(s token, a(sb) segments, i cursor) -> b`: 変換中の文字列を出す。`segments` は文節の字と、変換の対象かどうか。
//   `cursor` はバイト単位の位置で、負なら出さない。空の `segments` は、出していた文字列を消す。
// - `Commit(s token, s text, t field) -> b`: 出していた文字列を消し、`text` を確定した文字列として入れる。`field` は入れる先の
//   入力欄の番号で、今の入力欄と違えば入れない（確定するまでにフォーカスが別の入力欄へ移ったとき）。
// - `Aim(s token, b embedded, u pid, s x11) -> b`: 入力欄を探す範囲を変える。アプリが自分で動かすコンポジター（プロセス
//   `pid`。X11 のアプリは X ディスプレイ `x11`）の入力欄と、それ以外の入力欄は、同時にフォーカスを持てる。`embedded` が
//   `true` ならコンポジターの入力欄だけを、`false` ならそれ以外だけを、以下の「今の入力欄」にする。
// - `State(s token) -> (bbbt)`: 文字を入れられる入力欄があるか、伏せる欄（パスワードなど）か、打った字を覚えないよう求める欄
//   （プライベートブラウズなど）か、その入力欄の番号。番号は、入力欄が
//   フォーカスを得るたびに新しくなる。
// - シグナル `Changed(bbbt)`: `State` の内容が変わった。使っている接続にだけ送る。
// - シグナル `Cancelled()`: 出していた文字列を、アプリの要求によらず消した（物理キーボードで打った、入力欄がリセットされた）。
//   入力欄を離れたときも出していた文字列は消すが、通知するのは `Changed` だけにする（アプリは変換を続け、次の入力欄に出し直す）。
//   使っている接続にだけ送る。
//
// 返り値の `b` は、入れる先の入力欄があったか（ユーザーの入力メソッドが変換中の文字列を出している欄には出さない）。伏せる欄には `Preedit` を出さない。
//
// インターフェースを変えたら、名前の番号を上げる。fcitx5 は読み込んだ古いアドオンを再起動するまで使い続けるので、
// アプリが古いアドオンと話さないようにする。

#include <fcitx-module/dbus/dbus_public.h>
#include <fcitx-utils/capabilityflags.h>
#include <fcitx-utils/dbus/bus.h>
#include <fcitx-utils/dbus/message.h>
#include <fcitx-utils/dbus/objectvtable.h>
#include <fcitx-utils/dbus/servicewatcher.h>
#include <fcitx-utils/textformatflags.h>
#include <fcitx/addonfactory.h>
#include <fcitx/addoninstance.h>
#include <fcitx/addonmanager.h>
#include <fcitx/event.h>
#include <fcitx/inputcontext.h>
#include <fcitx/inputpanel.h>
#include <fcitx/instance.h>
#include <fcitx/text.h>

#include <sys/random.h>
#include <sys/socket.h>

#include <algorithm>
#include <chrono>
#include <cstdint>
#include <cstdlib>
#include <memory>
#include <string>
#include <tuple>
#include <vector>

namespace {

using Segment = fcitx::dbus::DBusStruct<std::string, bool>;
/// 入力欄があるか、伏せる欄か、入力欄の番号。
using Field = std::tuple<bool, bool, bool, uint64_t>;

class Desktop final : public fcitx::AddonInstance, public fcitx::dbus::ObjectVTable<Desktop> {
public:
    explicit Desktop(fcitx::Instance *instance) : instance_(instance) {
        auto *dbus = instance->addonManager().addon("dbus", true);
        if (!dbus) {
            return;
        }
        auto *bus = dbus->call<fcitx::IDBusModule::bus>();
        services_ = std::make_unique<fcitx::dbus::ServiceWatcher>(*bus);
        bus->addObjectVTable("/panther/desktop", "panther.Desktop5", *this);
        using fcitx::EventType;
        using fcitx::EventWatcherPhase;
        // 物理キーボードで打ったら、ユーザーの入力メソッドが処理する前に、出していた文字列を消す。
        watch(EventType::InputContextKeyEvent, EventWatcherPhase::PreInputMethod,
              [this](fcitx::Event &event) {
                  auto &key = static_cast<fcitx::KeyEvent &>(event);
                  if (!key.isRelease() && key.inputContext() == shown_.get()) {
                      cancel();
                  }
              });
        watch(EventType::InputContextFocusOut, EventWatcherPhase::PreInputMethod,
              [this](fcitx::Event &event) {
                  auto *ic = static_cast<fcitx::InputContextEvent &>(event).inputContext();
                  // ウィンドウを切り替える間に入力欄が一時的に無くなっても、アプリは変換を続ける。文字列は離れた欄から消す。
                  if (ic == shown_.get()) {
                      clear();
                  }
                  // この時点では、まだフォーカスが残って見える。
                  notify(ic);
              });
        watch(EventType::InputContextReset, EventWatcherPhase::PreInputMethod,
              [this](fcitx::Event &event) {
                  if (static_cast<fcitx::InputContextEvent &>(event).inputContext() ==
                      shown_.get()) {
                      cancel();
                  }
              });
        // フォーカスを得るたびに、入力欄に新しい番号を付ける（同じウィンドウの中で入力欄を移っても、同じ InputContext の
        // ことがある）。確定は、要求したときの番号の入力欄にだけ入れる。
        watch(EventType::InputContextFocusIn, EventWatcherPhase::PostInputMethod,
              [this](fcitx::Event &event) {
                  auto *ic = static_cast<fcitx::InputContextEvent &>(event).inputContext();
                  forget(ic);
                  history_.push_back({ic->watch(), ++numbers_});
                  notify(nullptr);
              });
        // 出している欄が伏せる欄になったら、出していた文字列を消す。
        watch(EventType::InputContextCapabilityChanged, EventWatcherPhase::PostInputMethod,
              [this](fcitx::Event &event) {
                  auto *ic = static_cast<fcitx::InputContextEvent &>(event).inputContext();
                  if (ic == shown_.get() && secret(ic)) {
                      clear();
                  }
                  notify(nullptr);
              });
    }

private:
    /// 文字を入れる先の入力欄。探す範囲（`Aim`）の中で、最後にフォーカスを得た欄が、まだフォーカスを持っていれば返す。
    fcitx::InputContext *focused() {
        for (auto entry = history_.rbegin(); entry != history_.rend(); ++entry) {
            auto *ic = entry->ic.get();
            if (ic && embedded(ic) == aimed_) {
                return ic->hasFocus() ? ic : nullptr;
            }
        }
        // アドオンを読み込む前からフォーカスのある欄。
        auto *last = instance_->lastFocusedInputContext();
        if (last && embedded(last) == aimed_) {
            return last->hasFocus() ? last : nullptr;
        }
        fcitx::InputContext *found = nullptr;
        instance_->inputContextManager().foreachFocused([this, &found](fcitx::InputContext *ic) {
            if (embedded(ic) != aimed_) {
                return true;
            }
            found = ic;
            return false;
        });
        return found;
    }

    /// 入力欄 `ic` が、アプリの動かすコンポジターのものか。コンポジターは fcitx5 にソケットを渡してつなぐので（表示の名前は
    /// `wayland:socket:<記述子>`）、ソケットの相手のプロセスで判別する。X11 のアプリの欄は、X ディスプレイで判別する。
    bool embedded(const fcitx::InputContext *ic) const {
        if (pid_ == 0) {
            return false;
        }
        const std::string display = ic->display();
        if (!x11_.empty() && display == "x11:" + x11_) {
            return true;
        }
        const std::string socket = "wayland:socket:";
        if (display.compare(0, socket.size(), socket) != 0) {
            return false;
        }
        const int fd = std::atoi(display.c_str() + socket.size());
        ucred peer{};
        socklen_t size = sizeof(peer);
        return getsockopt(fd, SOL_SOCKET, SO_PEERCRED, &peer, &size) == 0 &&
               static_cast<uint32_t>(peer.pid) == pid_;
    }

    /// `ic` と、無くなった入力欄を履歴から除く。
    void forget(const fcitx::InputContext *ic) {
        history_.erase(std::remove_if(history_.begin(), history_.end(),
                                      [ic](const Entry &entry) {
                                          return !entry.ic.isValid() || entry.ic.get() == ic;
                                      }),
                       history_.end());
    }

    bool aim(const std::string &token, bool embedded, uint32_t pid, const std::string &x11) {
        if (!allowed(token)) {
            return false;
        }
        aimed_ = embedded;
        pid_ = pid;
        x11_ = x11;
        // 範囲の外になった欄には、出していた文字列を残さない。
        if (shown_.get() != focused()) {
            clear();
        }
        notify(nullptr);
        return true;
    }

    static bool secret(fcitx::InputContext *ic) {
        return ic->capabilityFlags().test(fcitx::CapabilityFlag::Password);
    }

    /// 今の入力欄。`leaving` は、フォーカスを失う途中の入力欄。
    Field field(fcitx::InputContext *leaving) {
        auto *ic = focused();
        if (!ic || ic == leaving) {
            return {false, false, false, 0};
        }
        const bool hidden = secret(ic);
        const bool sensitive = ic->capabilityFlags().test(fcitx::CapabilityFlag::Sensitive);
        return {true, hidden, sensitive && !hidden, number(ic)};
    }

    /// 入力欄の番号。フォーカスを得るたびに新しくする（アドオンを読み込む前からフォーカスのある欄には、初めて照会したときに付ける）。
    uint64_t number(fcitx::InputContext *ic) {
        for (const auto &entry : history_) {
            if (entry.ic.get() == ic) {
                return entry.number;
            }
        }
        // フォーカスを得た順には加えない（最後に得た欄より前に置く）。
        history_.insert(history_.begin(), {ic->watch(), ++numbers_});
        return history_.front().number;
    }

    void notify(fcitx::InputContext *leaving) {
        auto now = field(leaving);
        if (now != reported_) {
            reported_ = now;
            tell(now);
        }
    }

    /// 入力欄の様子を、使っている接続にだけ通知する。
    void tell(const Field &field) {
        if (holder_.empty()) {
            return;
        }
        auto message = changedSignal.createSignal();
        message.setDestination(holder_);
        message << std::get<0>(field) << std::get<1>(field) << std::get<2>(field) << std::get<3>(field);
        message.send();
    }

    /// 呼んだのが、使っている接続で、合言葉も同じか。
    bool allowed(const std::string &token) {
        auto *message = currentMessage();
        if (holder_.empty() || !message || message->sender() != holder_ || token.size() != token_.size()) {
            return false;
        }
        // どこまで同じかで時間が変わらないように比べる。
        unsigned char differ = 0;
        for (size_t i = 0; i < token.size(); ++i) {
            differ |= static_cast<unsigned char>(token[i] ^ token_[i]);
        }
        return !differ;
    }

    std::string claim() {
        auto *message = currentMessage();
        if (!message) {
            return {};
        }
        auto sender = message->sender();
        if (!holder_.empty()) {
            return sender == holder_ ? token_ : std::string();
        }
        unsigned char bytes[16];
        if (getrandom(bytes, sizeof(bytes), 0) != static_cast<ssize_t>(sizeof(bytes))) {
            return {};
        }
        static constexpr char kDigits[] = "0123456789abcdef";
        std::string token;
        for (auto byte : bytes) {
            token += kDigits[byte >> 4];
            token += kDigits[byte & 15];
        }
        // 使っている接続が切れたら（アプリが終わるか落ちた）、出していた文字列を消し、ほかの接続が使えるようにする。切れたことを
        // 知る手段を用意できなければ、使わせない（切れた後も、ほかの接続が使えなくなる）。
        auto watching = services_->watchService(
            sender, [this](const std::string &, const std::string &, const std::string &now) {
                if (now.empty()) {
                    release();
                }
            });
        if (!watching) {
            return {};
        }
        holder_ = sender;
        token_ = token;
        holding_ = std::move(watching);
        return token_;
    }

    void release() {
        clear();
        holder_.clear();
        token_.clear();
        holding_.reset();
        aimed_ = false;
        pid_ = 0;
        x11_.clear();
    }

    /// 出していた文字列を消す。
    void clear() {
        if (auto *ic = shown_.get()) {
            show(ic, fcitx::Text());
        }
        shown_.unwatch();
    }

    void cancel() {
        clear();
        if (!holder_.empty()) {
            auto message = cancelledSignal.createSignal();
            message.setDestination(holder_);
            message.send();
        }
    }

    static void show(fcitx::InputContext *ic, const fcitx::Text &text) {
        ic->inputPanel().setClientPreedit(text);
        ic->updatePreedit();
    }

    bool preedit(const std::string &token, const std::vector<Segment> &segments, int32_t cursor) {
        if (!allowed(token)) {
            return false;
        }
        auto *ic = focused();
        if (!ic || secret(ic)) {
            clear();
            return false;
        }
        if (shown_.get() != ic) {
            clear();
            // ユーザーの入力メソッドが変換中の文字列を出していれば、上書きしない（消すと元に戻せない）。
            if (!ic->inputPanel().clientPreedit().toString().empty()) {
                return false;
            }
        }
        fcitx::Text text;
        for (const auto &segment : segments) {
            // DontCommit が無いと、入力欄を離れたときに fcitx5 が確定してしまう。
            fcitx::TextFormatFlags format{fcitx::TextFormatFlag::Underline,
                                          fcitx::TextFormatFlag::DontCommit};
            if (std::get<1>(segment)) {
                format |= fcitx::TextFormatFlag::HighLight;
            }
            text.append(std::get<0>(segment), format);
        }
        if (text.empty()) {
            clear();
            return true;
        }
        text.setCursor(cursor);
        shown_ = ic->watch();
        show(ic, text);
        return true;
    }

    bool commit(const std::string &token, const std::string &text, uint64_t field) {
        if (!allowed(token)) {
            return false;
        }
        auto *ic = focused();
        clear();
        // 要求した後にフォーカスが移った入力欄には入れない。
        if (!ic || number(ic) != field) {
            return false;
        }
        ic->commitString(text);
        return true;
    }

    /// 今の入力欄を返し、`Changed` でも通知する。返事とシグナルの順は決まらないので、アプリはシグナルの方を使う。
    Field state(const std::string &token) {
        if (!allowed(token)) {
            return {false, false, false, 0};
        }
        reported_ = field(nullptr);
        tell(reported_);
        return reported_;
    }

    template <typename F>
    void watch(fcitx::EventType type, fcitx::EventWatcherPhase phase, F handler) {
        watchers_.emplace_back(instance_->watchEvent(type, phase, std::move(handler)));
    }

    FCITX_OBJECT_VTABLE_METHOD(claim, "Claim", "", "s");
    FCITX_OBJECT_VTABLE_METHOD(preedit, "Preedit", "sa(sb)i", "b");
    FCITX_OBJECT_VTABLE_METHOD(commit, "Commit", "sst", "b");
    FCITX_OBJECT_VTABLE_METHOD(state, "State", "s", "bbbt");
    FCITX_OBJECT_VTABLE_METHOD(aim, "Aim", "sbus", "b");
    FCITX_OBJECT_VTABLE_SIGNAL(changed, "Changed", "bbbt");
    FCITX_OBJECT_VTABLE_SIGNAL(cancelled, "Cancelled", "");

    fcitx::Instance *instance_;
    std::unique_ptr<fcitx::dbus::ServiceWatcher> services_;
    /// 変換中の文字列を出している入力欄。
    fcitx::TrackableObjectReference<fcitx::InputContext> shown_;
    /// アドオンを使っている接続（D-Bus の一意の名前）と合言葉、その接続の監視。
    std::string holder_;
    std::string token_;
    std::unique_ptr<fcitx::HandlerTableEntry<fcitx::dbus::ServiceWatcherCallback>> holding_;
    Field reported_{false, false, false, 0};
    /// 入力欄と、その番号。後ろほど、最近フォーカスを得た欄である。
    struct Entry {
        fcitx::TrackableObjectReference<fcitx::InputContext> ic;
        uint64_t number;
    };
    std::vector<Entry> history_;
    /// 入力欄を探す範囲（`Aim`）。
    bool aimed_ = false;
    uint32_t pid_ = 0;
    std::string x11_;
    // fcitx5 を再起動すると、番号は別の値から始まる（前の fcitx5 宛ての確定を、新しい入力欄に入れない）。
    uint64_t numbers_ = static_cast<uint64_t>(std::chrono::system_clock::now().time_since_epoch().count());
    std::vector<std::unique_ptr<fcitx::HandlerTableEntry<fcitx::EventHandler>>> watchers_;
};

class Factory : public fcitx::AddonFactory {
    fcitx::AddonInstance *create(fcitx::AddonManager *manager) override {
        return new Desktop(manager->instance());
    }
};

} // namespace

FCITX_ADDON_FACTORY(Factory)
