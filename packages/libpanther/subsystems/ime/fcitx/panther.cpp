// fcitx5 のアドオン。候補の字と説明を、分けたまま D-Bus のシグナルで通知する。
//
// fcitx5 の入力コンテキスト（`dbusfrontend`）は、候補の字と説明をつなげた1つの文字列で送る（`textWithComment`）。説明の形は
// エンジンごとに違い、字にも空白や角かっこが入るので、つながった文字列からは分けられない。fcitx5 の中では、候補は字と説明を
// 別々に持っている。このアドオンは、候補の表示を更新するたびに、候補ごとの字・説明・間に空白を挟むかを送る。
//
// シグナル: パス `/candidates`、インターフェース `panther.Candidates`、名前 `Update`、内容 `a(ssb)`。並びは `dbusfrontend` が
// 送る候補と同じ（仮の候補はスキップする）。D-Bus モジュールの接続から送るので、同じ更新の候補の表示より後には届かない。
// 受け取る側は、字・空白・説明をつないだものが、届いた候補の文字列と一致するときだけ分ける。
//
// 候補の説明（`CandidateWord::comment`）は fcitx5 5.1.9 からある（それより前のバージョンでは作らない。`build.rs`）。間に空白を
// 挟むかの指定（`spaceBetweenComment`）は 5.1.20 からで、それより前の dbusfrontend はいつも空白を挟む。build.rs は、
// 5.1.20 以上なら `PANTHER_SPACE_BETWEEN_COMMENT` を定める。

#include <fcitx-module/dbus/dbus_public.h>
#include <fcitx-utils/dbus/bus.h>
#include <fcitx-utils/dbus/message.h>
#include <fcitx/addonfactory.h>
#include <fcitx/addoninstance.h>
#include <fcitx/addonmanager.h>
#include <fcitx/candidatelist.h>
#include <fcitx/event.h>
#include <fcitx/inputcontext.h>
#include <fcitx/inputpanel.h>
#include <fcitx/instance.h>

#include <memory>
#include <string>
#include <tuple>
#include <vector>

namespace {

using Word = fcitx::dbus::DBusStruct<std::string, std::string, bool>;

class Candidates final : public fcitx::AddonInstance {
public:
    explicit Candidates(fcitx::Instance *instance) : instance_(instance) {
        watcher_ = instance->watchEvent(
            fcitx::EventType::InputContextUpdateUI, fcitx::EventWatcherPhase::Default,
            [this](fcitx::Event &event) {
                auto &update = static_cast<fcitx::InputContextUpdateUIEvent &>(event);
                if (update.component() == fcitx::UserInterfaceComponent::InputPanel) {
                    send(update.inputContext());
                }
            });
    }

private:
    void send(fcitx::InputContext *ic) {
        auto *dbus = instance_->addonManager().addon("dbus", true);
        if (!dbus) {
            return;
        }
        auto *bus = dbus->call<fcitx::IDBusModule::bus>();
        std::vector<Word> words;
        // dbusfrontend と同じく、入力パネルが空なら候補は送らない。
        auto list = ic->inputPanel().empty() ? nullptr : ic->inputPanel().candidateList();
        if (list) {
            for (int i = 0, e = list->size(); i < e; i++) {
                const auto &word = list->candidate(i);
                if (word.isPlaceHolder()) {
                    continue;
                }
                words.emplace_back(instance_->outputFilter(ic, word.text()).toString(),
                                   instance_->outputFilter(ic, word.comment()).toString(),
#ifdef PANTHER_SPACE_BETWEEN_COMMENT
                                   word.spaceBetweenComment());
#else
                                   true);
#endif
            }
        }
        auto message = bus->createSignal("/candidates", "panther.Candidates", "Update");
        message << words;
        message.send();
    }

    fcitx::Instance *instance_;
    std::unique_ptr<fcitx::HandlerTableEntry<fcitx::EventHandler>> watcher_;
};

class Factory : public fcitx::AddonFactory {
    fcitx::AddonInstance *create(fcitx::AddonManager *manager) override {
        return new Candidates(manager->instance());
    }
};

} // namespace

FCITX_ADDON_FACTORY(Factory)
