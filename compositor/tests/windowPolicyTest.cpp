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

private slots:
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
                WindowPolicy policy;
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
                WindowPolicy policy;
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
                policy.showLauncher();
                QVERIFY(placement(policy, id(1)).focused);
                QVERIFY(!placement(policy, id(2)).visible);
                QVERIFY(!placement(policy, id(4)).visible);
        }

        void dialogsAndPopupsFollowTheirParentWithoutTakingBackgroundFocus()
        {
                WindowPolicy policy;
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

        void staleLaunchesAndSpoofedLabelsStayHidden()
        {
                WindowPolicy policy;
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

        void pendingAndLostContentReturnFocusToTheLauncher()
        {
                WindowPolicy policy;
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
                WindowPolicy policy;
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
