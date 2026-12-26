//! Mirror the taskbar buttons even while Smooth has hidden Explorer's bar.
//! Query the XAML bridge directly: a hidden Shell_TrayWnd has no UIA children.
use crate::{taskbar, util, Post};
use smooth_core::badges::{from_hint, Badges};
use std::time::Duration;
use windows::core::*;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::HKEY_CURRENT_USER;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::FindWindowExW;

struct Reader {
    client: IUIAutomation2,
    condition: IUIAutomationCondition,
    request: IUIAutomationCacheRequest,
}

impl Reader {
    fn new() -> Result<Self> {
        unsafe {
            let client: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
            client.SetConnectionTimeout(500)?;
            client.SetTransactionTimeout(500)?;
            let condition = client.CreateTrueCondition()?;
            let request = client.CreateCacheRequest()?;
            request.SetAutomationElementMode(AutomationElementMode_None)?;
            for key in [UIA_ClassNamePropertyId, UIA_AutomationIdPropertyId, UIA_HelpTextPropertyId] {
                request.AddProperty(key)?;
            }
            Ok(Self { client, condition, request })
        }
    }
    // One cached request per bar. Do not ask for titles or message content.
    fn read(&self, bar: HWND, output: &mut Badges) -> Result<()> {
        unsafe {
            let target = FindWindowExW(Some(bar), None, w!("Windows.UI.Composition.DesktopWindowContentBridge"), None).unwrap_or(bar);
            let root = self.client.ElementFromHandle(target)?;
            let all = root.FindAllBuildCache(TreeScope_Descendants, &self.condition, &self.request)?;
            for i in 0..all.Length()? {
                let Ok(button) = all.GetElement(i) else { continue };
                if button.CachedClassName().unwrap_or_default() != "Taskbar.TaskListButtonAutomationPeer" {
                    continue;
                }
                let Ok(hint) = button.CachedHelpText() else { continue };
                let Some(badge) = from_hint(&hint.to_string()) else { continue };
                let id = button.CachedAutomationId()?.to_string();
                let Some(app) = id.strip_prefix("Appid: ").filter(|s| !s.is_empty()) else { continue };
                if output.get(app).is_none() {
                    output.buttons.push((app.to_string(), badge));
                }
            }
        }
        Ok(())
    }
}

// Keep UI Automation and Explorer timeouts off the UI and notification threads.
pub fn watch(post: Post<Badges>) {
    util::thread("taskbar badges", move || {
        let Ok(reader) = Reader::new() else { return };
        let mut last = Badges::default();
        loop {
            let disabled = util::reg_u32(HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Explorer\Advanced", "TaskbarBadges") == Some(0);
            let mut now = Badges { disabled, buttons: vec![] };
            if !disabled {
                for bar in taskbar::explorer_bars() {
                    let _ = reader.read(bar, &mut now);
                }
            }
            if now != last {
                last = now.clone();
                post(now);
            }
            std::thread::sleep(Duration::from_millis(1500));
        }
    });
}
