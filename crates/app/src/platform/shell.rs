//! Windows shell surfaces that can temporarily cover the entire monitor.
pub fn is_shell(class: &str, owner: impl FnOnce() -> Option<String>) -> bool {
    match class {
        "Progman"
        | "WorkerW"
        | "Shell_TrayWnd"
        | "Shell_SecondaryTrayWnd"
        | "MultitaskingViewFrame"
        | "XamlExplorerHostIslandWindow"
        | "ForegroundStaging"
        | "TaskSwitcherWnd"
        | "TaskSwitcherOverlayWnd" => true,
        // Start and Search share CoreWindow with regular Store apps.
        "Windows.UI.Core.CoreWindow" => owner().is_some_and(|exe| {
            [
                "StartMenuExperienceHost.exe",
                "SearchHost.exe",
                "SearchApp.exe",
                "SearchUI.exe",
                "ShellExperienceHost.exe",
            ]
            .iter()
            .any(|host| exe.eq_ignore_ascii_case(host))
        }),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn switchers_and_task_view_do_not_need_a_process_query() {
        for class in [
            "MultitaskingViewFrame",
            "XamlExplorerHostIslandWindow",
            "ForegroundStaging",
            "TaskSwitcherWnd",
            "TaskSwitcherOverlayWnd",
            "Shell_TrayWnd",
            "Shell_SecondaryTrayWnd",
            "Progman",
            "WorkerW",
        ] {
            assert!(is_shell(class, || panic!("unexpected process query")));
        }
        assert!(!is_shell("Chrome_WidgetWin_1", || panic!("unexpected process query")));
    }

    #[test]
    fn start_and_search_are_not_store_apps() {
        let class = "Windows.UI.Core.CoreWindow";
        for exe in [
            "StartMenuExperienceHost.exe",
            "SEARCHHOST.EXE",
            "SearchApp.exe",
            "SearchUI.exe",
            "ShellExperienceHost.exe",
        ] {
            assert!(is_shell(class, || Some(exe.into())));
        }
        assert!(!is_shell(class, || Some("VideoPlayer.exe".into())));
        assert!(!is_shell(class, || None));
        assert!(!is_shell("ApplicationFrameWindow", || None));
    }
}
