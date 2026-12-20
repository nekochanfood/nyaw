// librime（中国語）と libhangul（韓国語）を、標準入出力で操作するための実行ファイル。
//
// 1 往復は「依頼を 1 つ受け取り、結果を返す」で、どちらも先頭に 4 バイトの長さ（リトルエンディアン）を付けた UTF-8 の文字列。
// 依頼（語は空白で区切る）:
//   begin <エンジン> [<項目>=<0 か 1>...]（項目が private なら、打った字を覚えない）
//                          変換中の文字列を捨て、エンジン（`rime:<入力方式>` か `hangul:<配列>`）に切り替える。項目は Rime の `switches`
//                          切り替えられたら結果は used 1（rime.dll を読み込めない、入力方式が無いなどで始められなければ空）
//   key <keysym> <修飾>    打鍵。修飾は Shift 1、Ctrl 2、Alt 4、Super 8 の和
//   select <位置>          候補を選ぶ
//   more                   続きの候補を読み足す
//   end                    変換中の文字列を捨てる
// 結果は「名前、空白、値」の行の並び。変換中の文字列と候補の行は、順に並べる。
//   used 1 / commit <文字列> / text <文字列> / focused <文字列> / cursor <バイト単位の位置> / candidate <文字列> /
//   note <直前の候補の説明> / selected <位置> / more 1
//
// 標準入力が閉じたら、学習した内容を保存して終わる。
// 使い方: <実行ファイル> <学習した内容の保存先>（辞書と rime.dll は、実行ファイルと同じ場所に置く）

#include <windows.h>

#include <fcntl.h>
#include <io.h>

#include <algorithm>
#include <cctype>
#include <cstdint>
#include <cstdio>
#include <cstdlib>
#include <memory>
#include <sstream>
#include <string>
#include <vector>

#include "hangul.h"
#include "rime_api.h"

namespace {

constexpr uint32_t kMaxRequest = 1 << 16;
// 前の実行ファイルが学習を書き出し終えるのを待つ時間の上限。呼び出し側が起動を待つ時間（30 秒）より短くする。
constexpr DWORD kLockWaitMs = 20000;
constexpr DWORD kLockRetryMs = 100;
// 一度に返す候補の数。
constexpr size_t kCandidates = 50;

enum Modifier { kShift = 1, kControl = 2, kAlt = 4, kSuper = 8 };
enum Keysym {
  kBackspace = 0xff08,
  kReturn = 0xff0d,
  kEscape = 0xff1b,
  kHanja = 0xff34,
  kUp = 0xff52,
  kDown = 0xff54,
  kF9 = 0xffc6,
  kFirstModifier = 0xffe1,  // Shift
  kLastModifier = 0xffee,   // Hyper
};

struct Segment {
  std::string text;
  bool focused = false;
};

struct Option {
  std::string name;
  bool on = false;
};

struct Outcome {
  bool used = false;
  std::string commit;
  std::vector<Segment> preedit;
  // preedit の中のカーソルの位置（バイト単位）。無ければ負。
  int cursor = -1;
  std::vector<std::string> candidates;
  // 候補の説明（Rime の comment、漢字の意味）。candidates と同じ位置。
  std::vector<std::string> notes;
  int selected = -1;
  bool more = false;
};

class Engine {
 public:
  virtual ~Engine() = default;
  // `name` はエンジンの中での名前（Rime の入力方式、libhangul の配列）。使えなければ false。
  virtual bool Begin(const std::string& name,
                     const std::vector<Option>& options) = 0;
  virtual Outcome Key(int keysym, int modifiers) = 0;
  virtual Outcome Select(size_t index) = 0;
  virtual Outcome More() = 0;
  virtual void End() = 0;
};

class Rime : public Engine {
 public:
  static std::unique_ptr<Engine> Create(const std::string& program,
                                        const std::string& profile) {
    const HMODULE library = ::LoadLibraryA((program + "\\rime.dll").c_str());
    if (library == nullptr) {
      std::fprintf(stderr, "cannot load rime.dll\n");
      return nullptr;
    }
    const auto get_api = reinterpret_cast<decltype(&rime_get_api)>(
        ::GetProcAddress(library, "rime_get_api"));
    if (get_api == nullptr) {
      return nullptr;
    }
    return std::unique_ptr<Engine>(new Rime(get_api(), program, profile));
  }

  ~Rime() override {
    End();
    // 学習した内容を書き出す。
    api_->finalize();
  }

  bool Begin(const std::string& name,
             const std::vector<Option>& options) override {
    End();
    session_ = api_->create_session();
    if (session_ == 0) {
      return false;
    }
    // 知らない入力方式や、ビルドした設定が無い入力方式でも、選べたことになる。設定を開き、入力方式の ID を読めたときだけ使える
    // ことにする。
    RimeConfig config = {nullptr};
    if (!api_->schema_open(name.c_str(), &config)) {
      return false;
    }
    // 覚えない入力では、学習した内容の辞書を使わせない。入力方式の設定は開いている間は共有され、選ぶときに読まれるので、選ぶ間だけ
    // 変える（ファイルには書かれない）。
    const char* const learns = "translator/enable_user_dict";
    const bool hides = std::any_of(options.begin(), options.end(), [](const Option& option) {
      return option.name == "private" && option.on;
    });
    Bool before = True;
    if (hides) {
      api_->config_get_bool(&config, learns, &before);
      api_->config_set_bool(&config, learns, False);
    }
    const bool selected = api_->select_schema(session_, name.c_str());
    if (hides) {
      api_->config_set_bool(&config, learns, before);
    }
    if (!selected) {
      api_->config_close(&config);
      return false;
    }
    const char* id = api_->config_get_cstring(&config, "schema/schema_id");
    bool ready = id != nullptr && name == id;
    api_->config_close(&config);
    RIME_STRUCT(RimeStatus, status);
    if (api_->get_status(session_, &status)) {
      ready = ready && name == status.schema_id && !status.is_disabled;
      api_->free_status(&status);
    } else {
      ready = false;
    }
    for (const Option& option : options) {
      if (option.name == "private") {
        continue;
      }
      api_->set_option(session_, option.name.c_str(), option.on);
    }
    return ready;
  }

  Outcome Key(int keysym, int modifiers) override {
    // Shift と Ctrl と Alt は X11 の、Super は IBus の番号。
    const int mask = (modifiers & kShift ? 1 << 0 : 0) |
                     (modifiers & kControl ? 1 << 2 : 0) |
                     (modifiers & kAlt ? 1 << 3 : 0) |
                     (modifiers & kSuper ? 1 << 26 : 0);
    shown_ = kCandidates;
    const bool used = api_->process_key(session_, keysym, mask);
    return Result(used);
  }

  Outcome Select(size_t index) override {
    shown_ = kCandidates;
    return Result(api_->select_candidate(session_, index));
  }

  Outcome More() override {
    shown_ += kCandidates;
    return Result(true);
  }

  void End() override {
    if (session_ != 0) {
      api_->destroy_session(session_);
      session_ = 0;
    }
  }

 private:
  Rime(RimeApi* api, const std::string& program, const std::string& profile)
      : api_(api), shared_(program + "\\rime"), user_(profile + "\\rime") {
    ::CreateDirectoryA(user_.c_str(), nullptr);
    RIME_STRUCT(RimeTraits, traits);
    traits.shared_data_dir = shared_.c_str();
    traits.user_data_dir = user_.c_str();
    traits.distribution_name = "Panther";
    traits.distribution_code_name = "panther-ime";
    traits.distribution_version = "1";
    traits.app_name = "rime.panther-ime";
    traits.min_log_level = 2;
    // ログをファイルに書かない（打った字が残らないようにする）。
    traits.log_dir = "";
    api_->setup(&traits);
    api_->initialize(&traits);
  }

  Outcome Result(bool used) {
    Outcome outcome;
    outcome.used = used;
    RIME_STRUCT(RimeCommit, commit);
    if (api_->get_commit(session_, &commit)) {
      outcome.commit = commit.text;
      api_->free_commit(&commit);
    }
    RIME_STRUCT(RimeContext, context);
    if (!api_->get_context(session_, &context)) {
      return outcome;
    }
    const RimeComposition& composition = context.composition;
    if (composition.length > 0 && composition.preedit != nullptr) {
      const std::string text = composition.preedit;
      const size_t start = std::min<size_t>(composition.sel_start, text.size());
      const size_t end =
          std::clamp<size_t>(composition.sel_end, start, text.size());
      outcome.preedit = {{text.substr(0, start)},
                         {text.substr(start, end - start), true},
                         {text.substr(end)}};
      outcome.cursor =
          static_cast<int>(std::min<size_t>(composition.cursor_pos, text.size()));
    }
    const RimeMenu& menu = context.menu;
    if (menu.num_candidates > 0) {
      outcome.selected =
          menu.page_no * menu.page_size + menu.highlighted_candidate_index;
      shown_ = std::max<size_t>(shown_, outcome.selected + 1);
      RimeCandidateListIterator candidate = {};
      if (api_->candidate_list_begin(session_, &candidate)) {
        while (api_->candidate_list_next(&candidate)) {
          if (outcome.candidates.size() == shown_) {
            outcome.more = true;
            break;
          }
          outcome.candidates.push_back(candidate.candidate.text);
          outcome.notes.push_back(candidate.candidate.comment != nullptr
                                      ? candidate.candidate.comment
                                      : "");
        }
        api_->candidate_list_end(&candidate);
      }
    }
    api_->free_context(&context);
    return outcome;
  }

  RimeApi* const api_;
  const std::string shared_;
  const std::string user_;
  RimeSessionId session_ = 0;
  size_t shown_ = kCandidates;
};

std::string ToUtf8(const ucschar* text) {
  std::wstring wide;
  // libhangul が返す字は、すべて基本多言語面にある。
  for (; *text != 0; ++text) {
    wide += static_cast<wchar_t>(*text);
  }
  const int count = static_cast<int>(wide.size());
  std::string utf8(wide.size() * 3, '\0');
  utf8.resize(::WideCharToMultiByte(CP_UTF8, 0, wide.data(), count, utf8.data(),
                                    static_cast<int>(utf8.size()), nullptr,
                                    nullptr));
  return utf8;
}

// 1 音節ずつ変換し、漢字キーか F9 で、その音節の漢字を候補に出す。
class Hangul : public Engine {
 public:
  explicit Hangul(const std::string& program)
      : dictionary_(program + "\\hanja.txt"), context_(hangul_ic_new("2")) {}

  ~Hangul() override {
    CloseList();
    hanja_table_delete(table_);
    hangul_ic_delete(context_);
  }

  bool Begin(const std::string& name, const std::vector<Option>&) override {
    End();
    if (context_ != nullptr && !name.empty()) {
      hangul_ic_select_keyboard(context_, name.c_str());
    }
    return context_ != nullptr;
  }

  Outcome Key(int keysym, int modifiers) override {
    Outcome outcome;
    if (keysym >= kFirstModifier && keysym <= kLastModifier) {
      return Result(std::move(outcome));
    }
    const bool shortcut = (modifiers & (kControl | kAlt | kSuper)) != 0;
    // ショートカットは候補を操作せず、候補を閉じて音節を確定してから、入力欄が使う。
    if (list_ != nullptr) {
      const int count = hanja_list_get_size(list_);
      if (!shortcut && (keysym == kUp || keysym == kDown)) {
        selected_ = (selected_ + (keysym == kDown ? 1 : count - 1)) % count;
        outcome.used = true;
        return Result(std::move(outcome));
      }
      if (!shortcut && keysym == kReturn) {
        return Select(selected_);
      }
      CloseList();
      if (!shortcut &&
          (keysym == kEscape || keysym == kHanja || keysym == kF9)) {
        outcome.used = true;
        return Result(std::move(outcome));
      }
    }
    if (!shortcut && keysym > 0x20 && keysym < 0x7f) {
      // Caps Lock では、大文字で打つ字（ㅃ など）にならない。
      const int key = std::isalpha(keysym) == 0 ? keysym
                      : modifiers & kShift      ? std::toupper(keysym)
                                                : std::tolower(keysym);
      outcome.used = hangul_ic_process(context_, key);
      outcome.commit = ToUtf8(hangul_ic_get_commit_string(context_));
    } else if (!shortcut && keysym == kBackspace) {
      outcome.used = hangul_ic_backspace(context_);
    } else if (!shortcut && (keysym == kHanja || keysym == kF9) &&
               !hangul_ic_is_empty(context_)) {
      OpenList();
      outcome.used = true;
    }
    // 使わない打鍵は呼び出し側が処理するので、その前に確定する。
    if (!outcome.used) {
      outcome.commit += ToUtf8(hangul_ic_flush(context_));
    }
    return Result(std::move(outcome));
  }

  Outcome Select(size_t index) override {
    Outcome outcome;
    if (list_ != nullptr &&
        index < static_cast<size_t>(hanja_list_get_size(list_))) {
      outcome.commit =
          hanja_list_get_nth_value(list_, static_cast<unsigned>(index));
      outcome.used = true;
      End();
    }
    return Result(std::move(outcome));
  }

  Outcome More() override { return Result({}); }

  void End() override {
    CloseList();
    hangul_ic_reset(context_);
  }

 private:
  void OpenList() {
    if (table_ == nullptr) {
      table_ = hanja_table_load(dictionary_.c_str());
    }
    const std::string key = ToUtf8(hangul_ic_get_preedit_string(context_));
    list_ = hanja_table_match_exact(table_, key.c_str());
    selected_ = 0;
  }

  void CloseList() {
    hanja_list_delete(list_);
    list_ = nullptr;
  }

  Outcome Result(Outcome outcome) {
    const std::string text =
        ToUtf8(hangul_ic_get_preedit_string(context_));
    outcome.preedit = {{text, list_ != nullptr}};
    if (list_ != nullptr) {
      for (int i = 0; i < hanja_list_get_size(list_); ++i) {
        outcome.candidates.push_back(hanja_list_get_nth_value(list_, i));
        const char* comment = hanja_list_get_nth_comment(list_, i);
        outcome.notes.push_back(comment != nullptr ? comment : "");
      }
      outcome.selected = selected_;
    }
    return outcome;
  }

  const std::string dictionary_;
  HangulInputContext* const context_;
  HanjaTable* table_ = nullptr;
  HanjaList* list_ = nullptr;
  int selected_ = 0;
};

// 使うエンジンだけを、初めて使うときに読み込む。
class Engines {
 public:
  Engines(std::string program, std::string profile)
      : program_(std::move(program)), profile_(std::move(profile)) {}

  // 1 つの依頼を処理する。知らない依頼なら false。
  bool Handle(const std::string& request, Outcome* outcome) {
    std::istringstream words(request);
    std::string command;
    words >> command;
    if (command == "begin") {
      std::string id;
      words >> id;
      std::vector<Option> options;
      std::string word;
      while (words >> word) {
        const size_t equals = word.find('=');
        if (equals == std::string::npos) {
          return false;
        }
        options.push_back(
            {word.substr(0, equals), word.substr(equals + 1) == "1"});
      }
      outcome->used = Begin(id, options);
      return true;
    }
    int value = 0;
    if (command == "key") {
      int modifiers = 0;
      if (!(words >> value >> modifiers)) {
        return false;
      }
      if (current_ != nullptr) {
        *outcome = current_->Key(value, modifiers);
      }
    } else if (command == "select") {
      if (!(words >> value) || value < 0) {
        return false;
      }
      if (current_ != nullptr) {
        *outcome = current_->Select(value);
      }
    } else if (command == "more") {
      if (current_ != nullptr) {
        *outcome = current_->More();
      }
    } else if (command == "end") {
      End();
    } else {
      return false;
    }
    return true;
  }

 private:
  // 始められたら true。
  bool Begin(const std::string& id, const std::vector<Option>& options) {
    End();
    const size_t colon = id.find(':');
    const std::string kind = id.substr(0, colon);
    std::unique_ptr<Engine>* engine = nullptr;
    if (kind == "rime") {
      engine = &rime_;
      if (rime_ == nullptr) {
        rime_ = Rime::Create(program_, profile_);
      }
    } else if (kind == "hangul") {
      engine = &hangul_;
      if (hangul_ == nullptr) {
        hangul_ = std::make_unique<Hangul>(program_);
      }
    }
    const std::string name =
        colon == std::string::npos ? "" : id.substr(colon + 1);
    if (engine != nullptr && *engine != nullptr &&
        (*engine)->Begin(name, options)) {
      current_ = engine->get();
    }
    return current_ != nullptr;
  }

  void End() {
    if (current_ != nullptr) {
      current_->End();
      current_ = nullptr;
    }
  }

  const std::string program_;
  const std::string profile_;
  std::unique_ptr<Engine> rime_;
  std::unique_ptr<Engine> hangul_;
  Engine* current_ = nullptr;
};

void Line(std::string* to, const char* name, std::string value) {
  if (value.empty()) {
    return;
  }
  std::replace(value.begin(), value.end(), '\n', ' ');
  *to += std::string(name) + ' ' + value + '\n';
}

std::string Serialize(const Outcome& outcome) {
  std::string reply;
  Line(&reply, "used", outcome.used ? "1" : "");
  Line(&reply, "commit", outcome.commit);
  for (const Segment& segment : outcome.preedit) {
    Line(&reply, segment.focused ? "focused" : "text", segment.text);
  }
  if (outcome.cursor >= 0) {
    Line(&reply, "cursor", std::to_string(outcome.cursor));
  }
  for (size_t i = 0; i < outcome.candidates.size(); ++i) {
    Line(&reply, "candidate", outcome.candidates[i]);
    if (i < outcome.notes.size()) {
      Line(&reply, "note", outcome.notes[i]);
    }
  }
  if (outcome.selected >= 0) {
    Line(&reply, "selected", std::to_string(outcome.selected));
  }
  Line(&reply, "more", outcome.more ? "1" : "");
  return reply;
}

bool Read(void* to, size_t size) {
  return std::fread(to, 1, size, stdin) == size;
}

bool Write(const std::string& bytes) {
  const uint32_t size = static_cast<uint32_t>(bytes.size());
  return std::fwrite(&size, sizeof(size), 1, stdout) == 1 &&
         std::fwrite(bytes.data(), 1, bytes.size(), stdout) == bytes.size() &&
         std::fflush(stdout) == 0;
}

// 保存先 `profile` を、このプロセスだけが使えるようにする（mozc/main.cc と同じ）。ロックはプロセスの終了で OS が外す
// （学習を書き出した後）。
//
// 呼び出し側もロックを持つが、呼び出し側が異常終了すると、その時点で外れる。この実行ファイルは標準入力が閉じてから
// 学習を書き出すので、次に起動した実行ファイルが書き出しの途中の内容を読んだり、学習の消去と重なったりしないように、
// 自分でも持つ。前の実行ファイルが終わるまで待ち、待ちきれなければ起動しない。
bool LockProfile(const std::string& profile) {
  const HANDLE file = ::CreateFileA(
      (profile + "\\engine.lock").c_str(), GENERIC_READ | GENERIC_WRITE,
      FILE_SHARE_READ | FILE_SHARE_WRITE | FILE_SHARE_DELETE, nullptr,
      OPEN_ALWAYS, FILE_ATTRIBUTE_NORMAL, nullptr);
  if (file == INVALID_HANDLE_VALUE) {
    return false;
  }
  for (DWORD waited = 0; waited < kLockWaitMs; waited += kLockRetryMs) {
    OVERLAPPED at = {};
    // ハンドルは閉じない（閉じるとロックが外れる）。
    if (::LockFileEx(file, LOCKFILE_EXCLUSIVE_LOCK | LOCKFILE_FAIL_IMMEDIATELY,
                     0, 1, 0, &at)) {
      return true;
    }
    if (::GetLastError() != ERROR_LOCK_VIOLATION) {
      break;
    }
    ::Sleep(kLockRetryMs);
  }
  ::CloseHandle(file);
  return false;
}

}  // namespace

int main(int argc, char** argv) {
  if (argc != 2) {
    std::fprintf(stderr, "usage: %s <profile directory>\n", argv[0]);
    return 2;
  }
  // libhangul は漢字の辞書をテキストとして開く。Windows では、改行が LF だけのファイルで ftell の位置がずれるので、既定を変える。
  ::_set_fmode(_O_BINARY);
  ::_setmode(::_fileno(stdin), _O_BINARY);
  ::_setmode(::_fileno(stdout), _O_BINARY);
  // マニフェストで ANSI の文字コードを UTF-8 にしているので、A の付く関数と argv は UTF-8 になる。
  std::string program(32768, '\0');
  program.resize(::GetModuleFileNameA(nullptr, program.data(),
                                      static_cast<DWORD>(program.size())));
  program.resize(program.find_last_of('\\'));

  // 保存先は呼び出し側が作るが、無ければ作る。学習を読む（エンジンを作る）前に取る。
  ::CreateDirectoryA(argv[1], nullptr);
  if (!LockProfile(argv[1])) {
    std::fprintf(stderr, "another engine is using the profile directory\n");
    return 1;
  }
  Engines engines(program, argv[1]);
  uint32_t size = 0;
  std::string request;
  while (Read(&size, sizeof(size))) {
    if (size > kMaxRequest) {
      std::fprintf(stderr, "request is too large\n");
      return 1;
    }
    request.resize(size);
    Outcome outcome;
    if (!Read(request.data(), size) || !engines.Handle(request, &outcome)) {
      std::fprintf(stderr, "broken request\n");
      return 1;
    }
    if (!Write(Serialize(outcome))) {
      return 1;
    }
  }
  return 0;
}
