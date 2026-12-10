#include "WindowPolicy.h"

#include <algorithm>
#include <QTest>

using namespace mosaic;

class WindowPolicyTest : public QObject
{
        Q_OBJECT

        static WindowId id(std::uint64_t value) { return static_cast<WindowId>(value); }

        static ApplicationIdentity application(const char *name, std::uint64_t run)
        {
                InvocationId invocation{};
                invocation[0] = 1;
                return {name, run, invocation};
        }

        static PolicyWindow shell()
        {
                return {{static_cast<ClientId>(1),
                         WindowRole::Primary,
                         std::nullopt,
                         "org.mosaic.shell",
                         WindowOwner::Shell,
                         std::nullopt},
                        640,
                        480,
                        true};
        }

        static PolicyWindow window(const ApplicationIdentity &application)
        {
                return {{static_cast<ClientId>(2),
                         WindowRole::Primary,
                         std::nullopt,
                         application.catalogueId,
                         WindowOwner::Application,
                         application},
                        900,
                        700,
                        true};
        }

        static WindowPlacement placement(const WindowPolicy &policy, WindowId id)
        {
                const auto placements = policy.placements();
                const auto it = std::find_if(
                        placements.begin(), placements.end(), [id](const auto &placement) {
                                return placement.id == id;
                        });
                return *it;
        }

        static WindowPolicy unlockedPolicy()
        {
                WindowPolicy policy;
                policy.setLocked(1, true);
                policy.setLocked(1, false);
                return policy;
        }

private slots:
        void topBarReservesSpaceWithoutTakingFocus()
        {
                auto policy = unlockedPolicy();
                const WindowGeometry output{20, 30, 480, 272};
                policy.setOutput(output);
                policy.updateWindow(id(1), shell());
                const auto app = application("example", 1);
                policy.updateWindow(id(2), window(app));
                auto bar = shell();
                bar.topBar = true;
                bar.ready = false;
                policy.updateWindow(id(3), bar);
                QVERIFY(policy.workArea() == output);
                QVERIFY(!placement(policy, id(3)).visible);
                const WindowGeometry barGeometry{20, 30, 480, 48};
                QVERIFY(placement(policy, id(3)).geometry == barGeometry);

                bar.ready = true;
                policy.updateWindow(id(3), bar);
                const WindowGeometry area{20, 78, 480, 224};
                QVERIFY(policy.workArea() == area);
                QVERIFY(placement(policy, id(1)).geometry == area);
                QVERIFY(placement(policy, id(1)).focused);
                QVERIFY(placement(policy, id(3)).visible);
                QVERIFY(!placement(policy, id(3)).focused);
                QVERIFY(!placement(policy, id(3)).fullscreen);
                QVERIFY(policy.activateApplication(app));
                QVERIFY(placement(policy, id(2)).geometry == area);
                QVERIFY(placement(policy, id(2)).focused);
                QVERIFY(placement(policy, id(3)).visible);

                policy.setOutput(WindowGeometry{0, 0, 640, 480});
                QVERIFY((policy.workArea() == WindowGeometry{0, 48, 640, 432}));
                QVERIFY((placement(policy, id(3)).geometry == WindowGeometry{0, 0, 640, 48}));
                QVERIFY(placement(policy, id(2)).focused);
                policy.removeWindow(id(3));
                QVERIFY((placement(policy, id(2)).geometry == WindowGeometry{0, 0, 640, 480}));
        }

        void dialogsAndNotificationsStayBelowTheBar()
        {
                auto policy = unlockedPolicy();
                policy.setOutput(WindowGeometry{20, 30, 480, 272});
                policy.updateWindow(id(1), shell());
                const auto app = application("example", 1);
                policy.updateWindow(id(2), window(app));
                auto bar = shell();
                bar.topBar = true;
                policy.updateWindow(id(3), bar);
                auto dialog = window(app);
                dialog.identity.role = WindowRole::Dialog;
                dialog.identity.parent = id(2);
                policy.updateWindow(id(4), dialog);
                auto popup = dialog;
                popup.identity.role = WindowRole::Popup;
                popup.identity.parent = id(4);
                policy.updateWindow(id(5), popup);
                auto card = shell();
                card.notification = true;
                card.width = 400;
                policy.updateWindow(id(6), card);
                QVERIFY(policy.activateApplication(app));
                const auto area = policy.workArea();
                for (const auto window : {id(2), id(4), id(5), id(6)}) {
                        const auto item = placement(policy, window);
                        QVERIFY(item.visible);
                        QVERIFY(item.geometry.x >= area.x && item.geometry.y >= area.y);
                        QVERIFY(item.geometry.x + item.geometry.width <= area.x + area.width);
                        QVERIFY(item.geometry.y + item.geometry.height <= area.y + area.height);
                }
                QVERIFY(placement(policy, id(4)).geometry == area);
                QVERIFY(placement(policy, id(6)).focused);
                QVERIFY(!placement(policy, id(3)).focused);
                QCOMPARE(policy.placements().back().id, id(3));
        }

        void lockingAndUnavailableBarsRestoreTheFullOutput()
        {
                auto policy = unlockedPolicy();
                const WindowGeometry output{0, 0, 480, 272};
                policy.setOutput(output);
                policy.updateWindow(id(1), shell());
                auto bar = shell();
                bar.topBar = true;
                policy.updateWindow(id(2), bar);
                policy.requestLock();
                QVERIFY(policy.workArea() == output);
                QVERIFY(placement(policy, id(1)).geometry == output);
                QVERIFY(!placement(policy, id(2)).visible);
                QVERIFY(!policy.allowsHiddenFrameCallbacks(id(2)));
                const auto generation = policy.lockStatus().generation;
                QVERIFY(policy.setLocked(generation, true));
                QVERIFY(placement(policy, id(1)).focused);
                QVERIFY(!placement(policy, id(2)).visible);
                QVERIFY(policy.setLocked(generation, false));
                QVERIFY(placement(policy, id(2)).visible);
                bar.ready = false;
                policy.updateWindow(id(2), bar);
                QVERIFY(policy.workArea() == output);
                bar.ready = true;
                bar.identity.owner = WindowOwner::Unassigned;
                policy.updateWindow(id(2), bar);
                QVERIFY(policy.workArea() == output);
                QVERIFY(!placement(policy, id(2)).visible);
                bar.identity.owner = WindowOwner::Shell;
                policy.updateWindow(id(2), bar);
                policy.setOutput(std::nullopt);
                QVERIFY(!placement(policy, id(2)).visible);
                policy.setOutput(WindowGeometry{0, 0, 20, 20});
                QCOMPARE(policy.workArea().height, 1);
                QCOMPARE(placement(policy, id(2)).geometry.height, 19);
        }

        void lockingHidesApplicationsUntilTheLockScreenIsConfirmed()
        {
                WindowPolicy policy;
                policy.setOutput(WindowGeometry{0, 0, 480, 272});
                const auto app = application("example", 1);
                policy.updateWindow(id(1), shell());
                policy.updateWindow(id(2), window(app));
                QVERIFY(policy.isLocked());
                QVERIFY(!placement(policy, id(1)).visible);
                QVERIFY(policy.allowsHiddenFrameCallbacks(id(1)));
                QVERIFY(!policy.allowsHiddenFrameCallbacks(id(2)));
                QVERIFY(!policy.allowsHiddenFrameCallbacks(id(99)));
                QVERIFY(!policy.activateApplication(app));
                QVERIFY(!policy.setLocked(1, false));
                QVERIFY(policy.setLocked(1, true));
                QVERIFY(placement(policy, id(1)).focused);
                QVERIFY(!policy.allowsHiddenFrameCallbacks(id(1)));
                QVERIFY(!placement(policy, id(2)).visible);
                QVERIFY(policy.setLocked(1, false));
                QVERIFY(policy.activateApplication(app));
                QVERIFY(placement(policy, id(2)).focused);

                QVERIFY(!placement(policy, id(1)).visible);
                QVERIFY(policy.allowsHiddenFrameCallbacks(id(1)));
                policy.requestLock();
                QVERIFY(policy.allowsHiddenFrameCallbacks(id(1)));
                const auto generation = policy.lockStatus().generation;
                QVERIFY(generation != 1);
                auto dialog = window(app);
                dialog.identity.role = WindowRole::Dialog;
                dialog.identity.parent = id(2);
                policy.updateWindow(id(3), dialog);
                dialog.identity.role = WindowRole::Popup;
                dialog.identity.parent = id(3);
                policy.updateWindow(id(4), dialog);
                policy.activateShell();
                QVERIFY(!policy.setLocked(1, false));
                QVERIFY(!policy.setLocked(generation, false));
                QVERIFY(!policy.activateApplication(app));
                for (const auto &item : policy.placements()) {
                        QVERIFY(!item.visible);
                        QVERIFY(!item.focused);
                }
                QVERIFY(policy.setLocked(generation, true));
                QVERIFY(placement(policy, id(1)).focused);
                for (const auto window : {id(2), id(3), id(4)})
                        QVERIFY(!placement(policy, window).visible);
                policy.requestLock();
                QVERIFY(!policy.setLocked(generation, false));
                const auto next = policy.lockStatus().generation;
                QVERIFY(policy.setLocked(next, true));
                QVERIFY(policy.setLocked(next, false));
                QVERIFY(placement(policy, id(1)).focused);
                QVERIFY(!placement(policy, id(2)).visible);
                QVERIFY(policy.activateApplication(app));
                QVERIFY(placement(policy, id(3)).focused);
        }

        void losingControlInvalidatesThePreviousLockScreen()
        {
                auto policy = unlockedPolicy();
                policy.setOutput(WindowGeometry{0, 0, 480, 272});
                policy.updateWindow(id(1), shell());
                const auto previous = policy.lockStatus().generation;
                policy.requestLock();
                QVERIFY(policy.isLocked());
                QVERIFY(!placement(policy, id(1)).visible);
                QVERIFY(!policy.setLocked(previous, true));
                QVERIFY(!policy.setLocked(previous, false));
                QVERIFY(policy.setLocked(policy.lockStatus().generation, true));
                QVERIFY(placement(policy, id(1)).focused);
        }

        void fullscreenFollowsTheActualOutput_data()
        {
                QTest::addColumn<int>("width");
                QTest::addColumn<int>("height");
                QTest::newRow("stm-panel") << 480 << 272;
                QTest::newRow("vga") << 640 << 480;
                QTest::newRow("qemu") << 1280 << 720;
        }

        void fullscreenFollowsTheActualOutput()
        {
                QFETCH(int, width);
                QFETCH(int, height);
                auto policy = unlockedPolicy();
                const WindowGeometry output{100, 50, width, height};
                policy.setOutput(output);
                policy.updateWindow(id(1), shell());
                const auto configured = placement(policy, id(1));
                QVERIFY(configured.geometry == output);
                QVERIFY(configured.fullscreen);
                QVERIFY(configured.visible);
                QVERIFY(configured.focused);
                const WindowGeometry resized{0, 0, height, width};
                policy.setOutput(resized);
                QVERIFY(placement(policy, id(1)).geometry == resized);
                policy.setOutput(std::nullopt);
                QVERIFY(!placement(policy, id(1)).visible);
                QVERIFY(!placement(policy, id(1)).focused);
        }

        void switchingRetainsBackgroundWindowsAndDoesNotActivateLateOnes()
        {
                auto policy = unlockedPolicy();
                policy.setOutput(WindowGeometry{0, 0, 480, 272});
                const auto a = application("a", 1);
                const auto b = application("b", 2);
                policy.updateWindow(id(1), shell());
                policy.updateWindow(id(2), window(a));
                policy.updateWindow(id(3), window(b));
                QVERIFY(placement(policy, id(1)).focused);
                QVERIFY(!placement(policy, id(2)).visible);
                policy.activateApplication(a);
                QVERIFY(placement(policy, id(2)).focused);
                QVERIFY(!placement(policy, id(1)).visible);
                QVERIFY(!placement(policy, id(3)).visible);
                auto dialog = window(b);
                dialog.identity.role = WindowRole::Dialog;
                dialog.identity.parent = id(3);
                policy.updateWindow(id(4), dialog);
                QVERIFY(!placement(policy, id(4)).visible);
                QVERIFY(placement(policy, id(2)).focused);
                policy.activateApplication(b);
                QVERIFY(placement(policy, id(4)).focused);
                QVERIFY(!placement(policy, id(2)).visible);
                policy.activateApplication(a);
                QVERIFY(placement(policy, id(2)).focused);
                QCOMPARE(policy.placements().size(), std::size_t(4));
                policy.activateShell();
                QVERIFY(placement(policy, id(1)).focused);
                QVERIFY(!placement(policy, id(2)).visible);
                QVERIFY(!placement(policy, id(4)).visible);
        }

        void dialogsAndPopupsFollowTheirParentWithoutTakingBackgroundFocus()
        {
                auto policy = unlockedPolicy();
                policy.setOutput(WindowGeometry{20, 30, 480, 272});
                const auto a = application("a", 1);
                policy.updateWindow(id(1), shell());
                policy.updateWindow(id(2), window(a));
                auto dialog = window(a);
                dialog.identity.role = WindowRole::Dialog;
                dialog.identity.parent = id(2);
                dialog.width = 200;
                dialog.height = 100;
                policy.updateWindow(id(3), dialog);
                auto popup = dialog;
                popup.identity.role = WindowRole::Popup;
                popup.identity.parent = id(3);
                popup.width = 80;
                popup.height = 40;
                policy.updateWindow(id(4), popup);
                policy.activateApplication(a);
                QVERIFY(placement(policy, id(2)).visible);
                QVERIFY(placement(policy, id(3)).focused);
                QVERIFY(!placement(policy, id(3)).fullscreen);
                QVERIFY((placement(policy, id(3)).geometry == WindowGeometry{160, 116, 200, 100}));
                QVERIFY(placement(policy, id(4)).visible);
                QVERIFY(!placement(policy, id(4)).focused);
                const auto placements = policy.placements();
                QCOMPARE(placements.back().id, id(4));
                policy.removeWindow(id(2));
                QVERIFY(!placement(policy, id(3)).visible);
                QVERIFY(!placement(policy, id(4)).visible);
                QVERIFY(placement(policy, id(1)).focused);
        }

        void notificationPreemptsDialogAndPopupFocus()
        {
                auto policy = unlockedPolicy();
                policy.setOutput(WindowGeometry{0, 0, 480, 272});
                const auto app = application("example", 1);
                policy.updateWindow(id(1), shell());
                policy.updateWindow(id(2), window(app));
                auto child = window(app);
                child.identity.role = WindowRole::Dialog;
                child.identity.parent = id(2);
                policy.updateWindow(id(3), child);
                child.identity.role = WindowRole::Popup;
                child.identity.parent = id(3);
                policy.updateWindow(id(4), child);
                QVERIFY(policy.activateApplication(app));

                auto card = shell();
                card.notification = true;
                card.width = 300;
                card.height = 120;
                policy.updateWindow(id(5), card);
                const auto overlay = placement(policy, id(5));
                QVERIFY(overlay.visible && overlay.focused && !overlay.fullscreen);
                const WindowGeometry centered{90, 76, 300, 120};
                QVERIFY(overlay.geometry == centered);
                QCOMPARE(policy.placements().back().id, id(5));
                for (const auto item : {id(2), id(3), id(4)}) {
                        QVERIFY(placement(policy, item).visible);
                        QVERIFY(!placement(policy, item).focused);
                }

                policy.removeWindow(id(5));
                QVERIFY(placement(policy, id(3)).focused);
                policy.updateWindow(id(5), card);
                policy.removeWindow(id(2));
                QVERIFY(placement(policy, id(5)).focused);
                policy.removeWindow(id(5));
                QVERIFY(placement(policy, id(1)).focused);
        }

        void notificationFollowsOutputAndConfirmedLock()
        {
                auto policy = unlockedPolicy();
                auto card = shell();
                card.notification = true;
                card.width = 400;
                card.height = 160;
                policy.updateWindow(id(1), shell());
                policy.updateWindow(id(2), card);
                QVERIFY(!placement(policy, id(2)).visible);
                policy.setOutput(WindowGeometry{10, 20, 272, 480});
                const WindowGeometry portrait{10, 180, 272, 160};
                QVERIFY(placement(policy, id(2)).geometry == portrait);
                QVERIFY(placement(policy, id(2)).focused);
                policy.setOutput(std::nullopt);
                QVERIFY(!placement(policy, id(2)).focused);
                policy.setOutput(WindowGeometry{0, 0, 480, 272});
                policy.requestLock();
                QVERIFY(!placement(policy, id(2)).visible);
                const auto generation = policy.lockStatus().generation;
                QVERIFY(policy.setLocked(generation, true));
                QVERIFY(!placement(policy, id(2)).visible);
                QVERIFY(placement(policy, id(1)).focused);
                QVERIFY(policy.setLocked(generation, false));
                QVERIFY(placement(policy, id(2)).focused);
                card.ready = false;
                policy.updateWindow(id(2), card);
                QVERIFY(!placement(policy, id(2)).visible);
                QVERIFY(placement(policy, id(1)).focused);
        }

        void staleLaunchesAndSpoofedLabelsStayHidden()
        {
                auto policy = unlockedPolicy();
                policy.setOutput(WindowGeometry{0, 0, 480, 272});
                const auto oldRun = application("a", 1);
                auto newRun = application("a", 2);
                policy.updateWindow(id(1), shell());
                policy.updateWindow(id(2), window(oldRun));
                policy.activateApplication(newRun);
                QVERIFY(!placement(policy, id(2)).visible);
                QVERIFY(placement(policy, id(1)).focused);
                newRun = oldRun;
                ++newRun.shellInvocation[0];
                policy.activateApplication(newRun);
                QVERIFY(!placement(policy, id(2)).visible);
                auto spoofed = window(newRun);
                spoofed.identity.owner = WindowOwner::Unassigned;
                spoofed.identity.appId = "org.mosaic.shell";
                policy.updateWindow(id(3), spoofed);
                QVERIFY(!placement(policy, id(3)).visible);
                policy.removeWindow(id(1));
                for (const auto &placement : policy.placements()) {
                        QVERIFY(!placement.visible);
                        QVERIFY(!placement.focused);
                }
        }

        void pendingAndLostContentReturnFocusToTheShell()
        {
                auto policy = unlockedPolicy();
                policy.setOutput(WindowGeometry{0, 0, 480, 272});
                const auto a = application("a", 1);
                auto app = window(a);
                app.ready = false;
                policy.updateWindow(id(1), shell());
                policy.updateWindow(id(2), app);
                policy.activateApplication(a);
                QVERIFY(placement(policy, id(1)).focused);
                app.ready = true;
                policy.updateWindow(id(2), app);
                QVERIFY(placement(policy, id(2)).focused);
                app.ready = false;
                policy.updateWindow(id(2), app);
                QVERIFY(placement(policy, id(1)).focused);
        }

        void oversizedAndInvalidDialogTreesAreContained()
        {
                auto policy = unlockedPolicy();
                const WindowGeometry output{0, 0, 480, 272};
                policy.setOutput(output);
                const auto a = application("a", 1);
                policy.updateWindow(id(1), window(a));
                auto dialog = window(a);
                dialog.identity.role = WindowRole::Dialog;
                dialog.identity.parent = id(1);
                policy.updateWindow(id(2), dialog);
                policy.activateApplication(a);
                QVERIFY(placement(policy, id(2)).geometry == output);
                dialog.identity.parent = id(2);
                policy.updateWindow(id(2), dialog);
                QVERIFY(!placement(policy, id(2)).visible);
                QVERIFY(placement(policy, id(1)).focused);
                dialog.identity.parent.reset();
                policy.updateWindow(id(2), dialog);
                QVERIFY(!placement(policy, id(2)).visible);
                policy.setOutput(WindowGeometry{0, 0, 0, 0});
                QVERIFY(!placement(policy, id(1)).focused);
        }
};

QTEST_GUILESS_MAIN(WindowPolicyTest)
#include "windowPolicyTest.moc"
