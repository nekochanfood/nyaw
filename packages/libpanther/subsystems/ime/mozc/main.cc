// mozc の変換エンジン（SessionHandler）を、標準入出力で操作するための実行ファイル。
//
// 1 往復は「mozc.commands.Input を受け取り、mozc.commands.Output を返す」で、どちらも先頭に 4 バイトの長さ
// （リトルエンディアン）を付ける。標準入力が閉じたら学習を保存して終わる。
// 使い方: <実行ファイル> <学習と設定の保存先>
//
// OS に導入された Mozc とは、サーバーも保存先も共有しない（mozc_server の IPC を使わず、保存先を必ず受け取る）。

// shellapi.h は windows.h の定義を使うので、整形で順番を入れ替えない。
// clang-format off
#include <windows.h>
#include <shellapi.h>
// clang-format on

#include <fcntl.h>
#include <io.h>

#include <cstdint>
#include <cstdio>
#include <memory>
#include <string>

#include "base/file_util.h"
#include "base/init_mozc.h"
#include "base/system_util.h"
#include "base/win32/wide_char.h"
#include "engine/engine_factory.h"
#include "protocol/commands.pb.h"
#include "session/session_handler.h"

#undef CreateDirectory

namespace {

// 打鍵と候補の操作だけを受け取るので、これより大きい要求は壊れている。
constexpr uint32_t kMaxRequest = 1 << 20;

bool Read(void* to, size_t size) {
  return std::fread(to, 1, size, stdin) == size;
}

bool Write(const std::string& bytes) {
  const uint32_t size = static_cast<uint32_t>(bytes.size());
  return std::fwrite(&size, sizeof(size), 1, stdout) == 1 &&
         std::fwrite(bytes.data(), 1, bytes.size(), stdout) == bytes.size() &&
         std::fflush(stdout) == 0;
}

}  // namespace

int main(int argc, char** argv) {
  // argv は ANSI のコードページなので、保存先は Unicode のコマンドラインから取る。
  int count = 0;
  wchar_t** args = ::CommandLineToArgvW(::GetCommandLineW(), &count);
  if (args == nullptr || count != 2) {
    std::fprintf(stderr, "usage: %s <profile directory>\n", argv[0]);
    return 2;
  }
  const std::string profile = mozc::win32::WideToUtf8(args[1]);
  ::LocalFree(args);
  ::_setmode(::_fileno(stdin), _O_BINARY);
  ::_setmode(::_fileno(stdout), _O_BINARY);

  // 保存先は自分で読んだので、mozc のフラグの解析には渡さない。
  int flags = 1;
  mozc::InitMozc(argv[0], &flags, &argv);
  if (!mozc::FileUtil::DirectoryExists(profile).ok() &&
      !mozc::FileUtil::CreateDirectory(profile).ok()) {
    std::fprintf(stderr, "cannot create the profile directory\n");
    return 1;
  }
  mozc::SystemUtil::SetUserProfileDirectory(profile);

  auto engine = mozc::EngineFactory::Create();
  if (!engine.ok()) {
    std::fprintf(stderr, "cannot create the conversion engine\n");
    return 1;
  }
  mozc::SessionHandler handler(*std::move(engine));

  uint32_t size = 0;
  std::string request;
  while (Read(&size, sizeof(size))) {
    if (size > kMaxRequest) {
      std::fprintf(stderr, "request is too large\n");
      return 1;
    }
    request.resize(size);
    mozc::commands::Command command;
    if (!Read(request.data(), size) ||
        !command.mutable_input()->ParseFromString(request)) {
      std::fprintf(stderr, "broken request\n");
      return 1;
    }
    handler.EvalCommand(&command);
    if (!Write(command.output().SerializeAsString())) {
      return 1;
    }
  }
  mozc::commands::Command sync;
  sync.mutable_input()->set_type(mozc::commands::Input::SYNC_DATA);
  handler.EvalCommand(&sync);
  return 0;
}
