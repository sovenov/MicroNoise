# Нативные аудиобиблиотеки MicroNoise

Эти три библиотеки x64 встраиваются в `MicroNoise.exe`. Cargo использует готовые
файлы из этой папки. Тексты лицензий из [`licenses/`](licenses/) копируются в
установщик и ZIP-архив.

| Файл | Источник и назначение |
| --- | --- |
| `libportaudio64bit.dll` | [PortAudio](https://github.com/PortAudio/portaudio), V19.7.0-devel без ASIO. Захват и вывод звука через WASAPI, DirectSound и MME. |
| `libspeexdsp.dll` | [SpeexDSP](https://github.com/xiph/speexdsp). Лёгкий режим шумоподавления. |
| `micronoise_rnnoise122.dll` | Мост к `RnNoiseCommonPlugin` из [Noise Suppression v1.22][release]. Интенсивный режим шумоподавления. |

```text
ec080194f01e4095c7fb43dbd7ed05af922c5b34295056a9ff56782741d65481  libportaudio64bit.dll
1d2f55c022c4e5e9cef225e8eb0ef27c52a50696e9900e9cb3a8e72a153aa935  libspeexdsp.dll
b0c1cf4f6538949fbfb22e03173d6b4893a4da84610fae0c2572fcd876762090  micronoise_rnnoise122.dll
```

## Пересборка моста RNNoise

В [`bridge/`](bridge/) лежат исходник моста и его сценарий сборки. Сценарий
загружает архив коммита `0b8c03b368ca609247a0cb65b0c8eb651759dd69` и проверяет
SHA-256 архива и модели из `external/rnnoise/src/rnnoise_data.c`. Вход и выход
моста представляют собой моно float32, 48 кГц, по 480 сэмплов. Порог VAD
составляет 85%, удержание после голоса 200 мс, задержка 30 мс.

Для пересборки нужны CMake 3.22 или новее, MSVC v143 x64 и Windows SDK. Выполните
команду из корня репозитория.

```bat
cmake -P rust\runtime\bridge\build_rnnoise.cmake
```

Для Visual Studio 2026 передайте `"-DVS_GENERATOR=Visual Studio 18 2026"`
перед `-P`. Аргумент `-DSOURCE_ARCHIVE` принимает путь к скачанному архиву
исходников для сборки без сети. По умолчанию DLL, рабочие исходники и лицензии
сохраняются в `build/rnnoise122/`. Папку вывода можно задать через
`-DOUTPUT_DIRECTORY`. Мост собирается со статической CRT и подсистемой Windows
версии 6.01, выбирая доступную реализацию RNNoise из базовой, SSE4.1 и AVX2.

[release]: https://github.com/werman/noise-suppression-for-voice/releases/tag/v1.22
