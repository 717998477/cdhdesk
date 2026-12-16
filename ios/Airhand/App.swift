import SwiftUI
import UIKit
import UserNotifications

@main
struct AirhandApp: App {
    @UIApplicationDelegateAdaptor(AppDelegate.self) var delegate
    @Environment(\.scenePhase) private var phase
    @State private var app = AppModel.shared

    var body: some Scene {
        WindowGroup {
            RootView(app: app)
                .preferredColorScheme(.dark)
                .tint(Theme.accent)
        }
        .onChange(of: phase) { _, p in
            app.controller.setForeground(p == .active)
            app.session?.setBackground(p == .background)
            if p == .active {
                app.hostLive = HostLive.load()
                // 自动检查更新（打开了的话，最多 6 小时一次）：找到了提示一次，点“查看”打开发布页面
                app.updater.autoCheck()
            }
            // 切到别的应用一会儿（复制个东西）再回来，会话不断：系统给的后台时间里连接保持着（终端也是；
            // 被系统挂起断了的话，对方把终端留着，回来时重连接回原来的终端）
            if p == .background, app.session != nil || !app.terminals.isEmpty {
                BackgroundTask.begin()
            } else if p == .active {
                BackgroundTask.end()
            }
        }
    }
}

enum BackgroundTask {
    private static var id: UIBackgroundTaskIdentifier = .invalid

    static func begin() {
        guard id == .invalid else { return }
        id = UIApplication.shared.beginBackgroundTask(withName: "airhand-session") { end() }
    }

    static func end() {
        guard id != .invalid else { return }
        UIApplication.shared.endBackgroundTask(id)
        id = .invalid
    }
}

final class AppDelegate: NSObject, UIApplicationDelegate {
    func application(_ application: UIApplication, didFinishLaunchingWithOptions launchOptions: [UIApplication.LaunchOptionsKey: Any]? = nil) -> Bool {
        Native.initialize()
        return true
    }

    func application(_ application: UIApplication, supportedInterfaceOrientationsFor window: UIWindow?) -> UIInterfaceOrientationMask {
        // 菜单也跟着所在窗口的远程画面转。会话收回后不在 App 上留下方向锁。
        if let root = window?.rootViewController, let session = SessionPresenter.findSession(root), !session.isBeingDismissed {
            return session.supportedInterfaceOrientations
        }
        return UIDevice.current.userInterfaceIdiom == .phone ? .allButUpsideDown : .all
    }
}

struct RootView: View {
    @Bindable var app: AppModel

    var body: some View {
        TabView(selection: $app.tab) {
            ConnectView(app: app)
                .tabItem { Label(L.t("tab_connect"), systemImage: "display") }
                .tag(AppModel.Tab.connect)
            ShareView(app: app)
                .tabItem { Label(L.t("tab_share"), systemImage: "dot.radiowaves.left.and.right") }
                .tag(AppModel.Tab.share)
            SettingsView(app: app)
                .tabItem { Label(L.t("tab_settings"), systemImage: "gearshape") }
                .tag(AppModel.Tab.settings)
        }
        .toasts(app)
        .onOpenURL { url in app.open(url) }
        #if DEBUG
        .task {
            // 开发用：xcrun simctl launch <模拟器> app.airhand.ios -AirhandConnect 123456 [-AirhandPairing 654321]
            switch UserDefaults.standard.string(forKey: "AirhandTab") {
            case "share": app.tab = .share
            case "settings": app.tab = .settings
            default: break
            }
            if UserDefaults.standard.bool(forKey: "AirhandHostSelfTest") { DebugHost.start() }
            if let code = UserDefaults.standard.string(forKey: "AirhandConnect") {
                try? await Task.sleep(for: .seconds(1.5))
                app.connect(code: code, pairing: UserDefaults.standard.string(forKey: "AirhandPairing"))
            }
        }
        #endif
        .sheet(item: $app.pairingFor) { req in
            PairingSheet(app: app, request: req)
                .presentationDetents([.medium, .large])
        }
    }
}
