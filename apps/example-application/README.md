# Example Application

Example Application is a standalone Qt Widgets workload for comparing application startup and memory use. It generates deterministic 640×480 grayscale frames at 5 frames per second. Each frame contains textured content and moving bright defects. A worker applies a 3×3 filter and threshold, then publishes a preview with detected defects highlighted. Processing continues while the preview is hidden; only the latest preview is retained.

At startup, the worker prefills 20 raw frames (about 5.9 MiB) before processing. This makes worker startup and initial buffering part of the measured workload.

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
/tmp/mosaic-example-app-install/bin/example-application
```

Change `CMAKE_PREFIX_PATH` to the Qt 6 installation on other systems. The app selects QWidget software painting for these runs. The manifest declares the application; the current shell does not yet compose or launch this app.

Run the standalone processing tests from the repository root:

```sh
cmake -S apps/example-application/tests -B /tmp/mosaic-example-app-tests \
  -DCMAKE_PREFIX_PATH=/opt/homebrew/opt/qt \
  -DCMAKE_BUILD_TYPE=Release
cmake --build /tmp/mosaic-example-app-tests -j4
ctest --test-dir /tmp/mosaic-example-app-tests --output-on-failure
```

## Repeatable measurement

Measure startup-to-first-result on the same machine and software backend for each comparison:

1. Record the device/CPU, operating system, Qt version, build type, display resolution, and rendering backend.
2. Record the time immediately before launch and when the `first-frame-ready` log message appears. Their difference is startup-to-first-result latency; the message includes the frame, defect count, and processing time.
3. Run one unrecorded warmup, then repeat the first-result measurement at least five times. Report each result and the median.
4. After a 10-second settling period, measure CPU use and resident memory for 30 seconds. Record the process-monitor tool and sampling interval. Capture peak resident memory during startup separately.

Keep the frame size, 5 FPS rate, 20-frame prefill, backend, and display settings fixed across runs. These measurements characterize the standalone host application. They do not establish Mosaic shell integration or target-device performance; record target results separately on the intended hardware and configuration.
