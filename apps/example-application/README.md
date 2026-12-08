# Example Application

Example Application combines a synthetic image inspection workload with a separate telemetry display. The app generates deterministic 640×480 grayscale frames at 5 frames per second. Each frame contains textured content and moving bright defects. A worker applies a 3×3 filter and threshold, then publishes a preview with detected defects highlighted. Processing continues while the preview is hidden; only the latest preview is retained.

At startup, the worker prefills 20 raw frames (about 5.9 MiB) before processing. This makes worker startup and initial buffering part of the measured workload.

The layout fits the STM32MP135F-DK's 480×272 display and larger QEMU windows. The preview scales with the window, and telemetry and statistics wrap as needed. The title's tooltip contains the workload description.

## Build and run

With Qt 6 Widgets and CMake installed, run from the repository root:

```sh
cmake -S apps/example-application/app -B /tmp/mosaic-example-app-build \
  -DCMAKE_PREFIX_PATH=/opt/homebrew/opt/qt \
  -DCMAKE_BUILD_TYPE=Release \
  -DCMAKE_INSTALL_PREFIX=/tmp/mosaic-example-app-install \
  -DMOSAIC_APP_EXECUTABLE=example-application
cmake --build /tmp/mosaic-example-app-build -j4
cmake --install /tmp/mosaic-example-app-build
```

Change `CMAKE_PREFIX_PATH` to the Qt 6 installation on other systems. The app uses QWidget software painting. On the target image, systemd starts the telemetry service and it writes `/run/example-application/telemetry.json`.

For a local run, install the client using the [native notification SDK instructions](../../docs/notifications.rst#native-editor-setup), then build the telemetry service:

```sh
cmake -S apps/example-application/services/telemetry -B /tmp/mosaic-example-telemetry-build \
  -DCMAKE_PREFIX_PATH="$PWD/build/notification-sdk;/opt/homebrew/opt/qt" -DCMAKE_BUILD_TYPE=Release
cmake --build /tmp/mosaic-example-telemetry-build -j4
```

Run the writer in one terminal:

```sh
/tmp/mosaic-example-telemetry-build/example-application-telemetry \
  --output /tmp/example-application-telemetry.json
```

Run the GUI in another terminal:

```sh
/tmp/mosaic-example-app-install/bin/example-application \
  --telemetry-file /tmp/example-application-telemetry.json
```

The service writes an atomic JSON snapshot immediately and once per second. Its contract is documented in `services/telemetry/README.md`. The app rereads the file once per second. It shows **available** for a valid snapshot no more than 3 seconds old, **stale** for an older snapshot, and **unavailable** when the file is missing or invalid. Stop the writer and wait four seconds to see stale data; restart it to return to available. The writer is independent of the GUI: close the app while leaving the service running, then inspect the JSON file again after a few seconds to see its sequence advance.

On the target, selecting Example Application in the Mosaic launcher opens its inspection window. The telemetry service starts at boot.

## Standalone app tests

Run the image processing and telemetry parser tests from the repository root:

```sh
cmake -S apps/example-application/tests -B /tmp/mosaic-example-app-tests \
  -DCMAKE_PREFIX_PATH=/opt/homebrew/opt/qt -DCMAKE_BUILD_TYPE=Release
cmake --build /tmp/mosaic-example-app-tests -j4
ctest --test-dir /tmp/mosaic-example-app-tests --output-on-failure
```

The service writer contract test is in `services/telemetry/README.md` and is opt-in with `-DBUILD_TESTING=ON`.

## Repeatable image workload measurement

Measure startup-to-first-result on the same machine and software backend for each comparison:

1. Record the device/CPU, operating system, Qt version, build type, display resolution, and rendering backend.
2. Record the time immediately before launch and when the `first-frame-ready` log message appears. Their difference is startup-to-first-result latency; the message includes the frame, defect count, and processing time.
3. Run one unrecorded warmup, then repeat the first-result measurement at least five times. Report each result and the median.
4. After a 10-second settling period, measure CPU use and resident memory for 30 seconds. Record the process-monitor tool and sampling interval. Capture peak resident memory during startup separately.

Keep the frame size, 5 FPS rate, 20-frame prefill, backend, and display settings fixed across runs. These measurements characterize the standalone host application. They do not establish Mosaic shell integration or target-device performance; record target results separately on the intended hardware and configuration.
