# Live Formant をビルドして試す

[English](../en/build.md) · [基本設計](../../README.ja.md)

## プラグインをビルドする

Apple シリコン搭載の Mac では Xcode とコマンドラインツールを使います。Windows x64 では Visual Studio 2022、MSVC、Windows SDK を入れた開発用シェルを使います。どちらも CMake 3.25 以降と、rustup で管理する Rust が必要です。プロジェクトは Rust 1.96.0 を選びます。ビルド対象は macOS 13.0 以降です。初回のビルドにはインターネット接続が必要です。プラグインはオフラインで使えます。

リポジトリの一番上で次のコマンドを実行します。OS ごとにビルド先を分けてください。標準の設定でリリース用のプラグインと、テスト用の小さなホストができます。CMake は成果物を `build/plugins` に置きます。インストール済みのプラグインは変更しません。

```sh
cmake -S . -B build -DCMAKE_BUILD_TYPE=Release
cmake --build build --config Release --parallel 2
ctest --test-dir build -C Release --output-on-failure -j 1
```

[開発キットの定義](../../cmake/Kits.cmake)で VST3 SDK 3.8.1、AudioUnitSDK 1.4.0、CLAP 1.2.11 のコミットと、ダウンロードしたファイルを照合するハッシュ値を固定しています。CMake は `build/kits` に展開します。同じ配置で展開済みのものを使うときは `-DLF_SDK_DIR=<directory>` で場所を指定します。版を変えたときは新しいディレクトリを使ってください。Rust の依存関係は [Cargo.lock](../../Cargo.lock) で固定しています。macOS で bindgen-cli 0.72.1 と cbindgen 0.29.2 が使える場合は、`sh scripts/check-bindings.sh` で接続部を再生成し、リポジトリ内のファイルと照合できます。

## 配布用ファイルを検査する

Python 3.11 以降を使い、出力先は新しいディレクトリにします。[梱包ツール](../../scripts/package.py)は各ライセンス文書をビルドに使った原本と照合し、ファイル一覧を検査して、展開したコピーから各プラグインを読み込みます。両 OS で CPU の種類、依存先、ホストが呼び出す入口を検査し、macOS では登録情報と署名も調べます。各形式の版は Cargo.toml から取得します。[自動試験](../../.github/workflows/packages.yml)では各 ZIP と照合用の SHA-256 を7日間保存します。Apple シリコン用 ZIP は試験用のアドホック署名付きです。Windows x64 用 ZIP には Authenticode 署名がありません。

両 OS で、CTest と梱包ツールは試験用ホストを使い、VST3 の音声処理部と制御部が `PClassInfo2.version` で返す版を `Cargo.toml` の版と照合します。

下のコマンドは `build/kits` を使います。CMake に `-DLF_SDK_DIR=<directory>` を指定した場合は、コマンドの末尾に `--kits <directory>` を足して、梱包ツールにも同じディレクトリを指定してください。

```sh
python3 scripts/package.py build dist
```

## 使う形式を1つ選ぶ

ホストを終了してから、そのホストに合う形式を1つコピーします。macOS では下のフォルダにバンドルを丸ごとコピーします。フォルダがなければ作ります。Windows ではホストが検索するプラグイン用フォルダに VST3 バンドルか CLAP ファイルをコピーします。同梱のライセンス文書も保管してください。手元で作る macOS 版にはローカル用の署名を付けます。Apple の公証は受けていません。

| ファイル | macOS のユーザー用フォルダ | Windows |
| --- | --- | --- |
| `Live Formant.vst3` | `~/Library/Audio/Plug-Ins/VST3/` | `Contents/x86_64-win` を含むバンドル |
| `Live Formant.component` | `~/Library/Audio/Plug-Ins/Components/` | — |
| `Live Formant.clap` | `~/Library/Audio/Plug-Ins/CLAP/` | 単一ファイル |

1. ホストを起動し、エフェクトを再検索します。モノラルかステレオの音声トラックに **Live Formant** を挿します。サンプルレートは 44.1、48、88.2、96 kHz から選びます。音声機器が対応していれば、まず 48 kHz、バッファー 64 フレームで試します。
2. 最初は録音した話し声で試します。初期値はすべてゼロで、バイパスはオフです。第1フォルマントを +1.25 半音、第2フォルマントを −0.80 半音にし、明るさを 0 dB に保ちます。「音量超過」が出たら出力音量を下げてください。バイパスをオンにすると原音の音量に戻ります。
3. マイクで使うときは[自分の声を聞く経路](monitoring.md)を1本にします。入力の取り込みと出力先の指定はホストが受け持ちます。プラグインは音声機器を直接開きません。ホストによっては共通の操作画面だけを表示したり、メーターの情報を渡さなかったりします。VST3 で表示データを渡せない場合も、音声処理と5つの操作は使えます。

## 検査を再現する

```sh
cargo test --locked --release -j 2 -- --test-threads=2
cargo run --locked --release -j 2 --example verify
```

[合成音の試験](../../examples/verify.rs)は[検証計画](verification.md)の2種類の音を生成します。基音を2つの方法で測り、倍音の強さを目標と比べ、母音を切り替えた全48条件の結果を出します。[テスト用ホスト](../../tests/host.cpp)は形式ごとに別のプロセスで完成したプラグインを読み込みます。入力には合成音を使い、音声機器を開きません。環境変数 `LF_BENCH=1` を設定し、`ctest --test-dir build -C Release -V -j 1 -R "^(clap|vst3|au)$"` を実行します。各形式でサンプルレート、チャンネル数、ブロック長の組み合わせごとに100回の準備運転後、1,000回の処理時間を測ります。出力が有限で、無音や原音のままになっていないことを確認します。処理時間の中央値、99%が収まる値、最大値、1ブロックの持ち時間をマイクロ秒で示し、期限を超えた回数も記録します。CI は[測定条件の一覧](../../scripts/check-timings.py)に漏れがないかを確かめ、共有環境での期限超過を報告します。自分の声が聞こえるまでの遅延は別に測ります。

テスト用ホストは [macOS](../../tests/render_probe.cpp) と [Windows](../../tests/windows_probe.cpp) で、読み込んだ各形式の音声処理中の呼び出しを監視します。Windows ではテスト用ホストだけに Microsoft Detours を組み込みます。版とアーカイブのハッシュ値は [Tests.cmake](../../cmake/Tests.cmake) で固定します。監視はホストのプロセス内に限り、呼び出したスレッドで各ファイルに挙げた関数の分類だけを記録します。メモリーの確保と解放、ロック、待機、入出力を意図的に起こし、続いてプラグインの準備時のメモリー確保も検出できることを確かめます。対象の音声処理中に監視した呼び出しがあれば試験は失敗します。

## 測定した範囲

Apple シリコン搭載の Mac で macOS 27.2.1 を使い、3形式ともテスト用ホストで音声処理、設定の保存と復元、遅延の申告、操作画面の試験に合格しました。Steinberg の検証ツールは47件合格しました。CLAP の検証ツールは33件合格、10件スキップ、`process-varying-sample-rates` の1件が 8 kHz で失敗しました。[音声形式の取り決め](formats.md)に従い、上記4種類以外のレートは拒否します。Windows ホストでの動作、Apple の `auval` による検査、実際のライブ配信、耳で聞いた音質は、この結果からは判断できません。

| 48 kHz の合成音の試験 | 結果 |
| --- | --- |
| 幅の広い山を持つ音 | 96/96 条件で改善。平均誤差は 9.40 dB から 4.48 dB に低下 |
| 共鳴器を直列につないだ音 | 60/64 条件で改善。平均誤差は 4.77 dB から 2.37 dB に低下。225 Hz 以上では 28/32 条件で改善 |
| 160条件での基音のずれの最大値 | 0.01 Hz 刻みの探索では 0.00 Hz、波形の繰り返しから求める方法では 0.0029 Hz |
| 48回の切り替えへの追従時間 | 中央の2件は 25 ms と 25 ms、中央値 25 ms、最大 30 ms |

2種類目の音で誤差が増えた4条件は、いずれも高い声の範囲です。分析が特定の倍音を追うことがあります。配信前に、実際に使う声の高さで音量をそろえて聞き比べてください。

---

VST is a registered trademark of Steinberg Media Technologies GmbH.
