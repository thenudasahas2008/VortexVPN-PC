use std::net::{IpAddr, Ipv4Addr, ToSocketAddrs};
use std::os::windows::process::CommandExt;
use std::process::Command;

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const KS_RULE_V4: &str = "VortexVPN_KillSwitch_IPv4";
const KS_RULE_V6: &str = "VortexVPN_KillSwitch_IPv6";

pub fn is_elevated() -> bool {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
        use windows_sys::Win32::Security::{
            GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
        };
        use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut size: u32 = 0;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            &mut elevation as *mut _ as *mut _,
            std::mem::size_of::<TOKEN_ELEVATION>() as u32,
            &mut size,
        );
        CloseHandle(token);
        ok != 0 && elevation.TokenIsElevated != 0
    }
    #[cfg(not(windows))]
    {
        false
    }
}

pub fn set_vpn_keep_awake(active: bool) {
    #[cfg(windows)]
    {
        use std::sync::mpsc;
        use std::sync::OnceLock;
        static KEEPALIVE_TX: OnceLock<mpsc::Sender<bool>> = OnceLock::new();
        let tx = KEEPALIVE_TX.get_or_init(|| {
            let (s, r) = mpsc::channel::<bool>();
            std::thread::spawn(move || {
                use windows_sys::Win32::System::Power::{
                    SetThreadExecutionState, ES_CONTINUOUS, ES_SYSTEM_REQUIRED,
                };
                while let Ok(enable) = r.recv() {
                    let flags = if enable {
                        ES_CONTINUOUS | ES_SYSTEM_REQUIRED
                    } else {
                        ES_CONTINUOUS
                    };
                    unsafe {
                        SetThreadExecutionState(flags);
                    }
                }
            });
            s
        });
        let _ = tx.send(active);
    }
    #[cfg(not(windows))]
    {
        let _ = active;
    }
}

pub fn relaunch_elevated(args: &str) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let exe = std::env::current_exe().map_err(|e| format!("Cannot get exe path: {e}"))?;
        let verb: Vec<u16> = OsStr::new("runas\0").encode_wide().collect();
        let file: Vec<u16> = exe.as_os_str().encode_wide().chain(Some(0)).collect();
        let params: Vec<u16> = OsStr::new(args).encode_wide().chain(Some(0)).collect();

        let res = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                verb.as_ptr(),
                file.as_ptr(),
                if args.is_empty() { std::ptr::null() } else { params.as_ptr() },
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        };
        if (res as isize) <= 32 {
            return Err("UAC elevation was cancelled or failed".into());
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        Err("Windows only".into())
    }
}

pub fn trim_process_memory() {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::Memory::SetProcessWorkingSetSizeEx;
        use windows_sys::Win32::System::Threading::GetCurrentProcess;
        SetProcessWorkingSetSizeEx(GetCurrentProcess(), usize::MAX, usize::MAX, 0);
    }
}

pub fn get_process_ram_mb() -> f64 {
    // Lightweight self-query via Windows API K32GetProcessMemoryInfo or tasklist fallback
    #[cfg(windows)]
    {
        #[repr(C)]
        #[allow(non_snake_case)]
        struct PROCESS_MEMORY_COUNTERS {
            cb: u32,
            PageFaultCount: u32,
            PeakWorkingSetSize: usize,
            WorkingSetSize: usize,
            QuotaPeakPagedPoolUsage: usize,
            QuotaPagedPoolUsage: usize,
            QuotaPeakNonPagedPoolUsage: usize,
            QuotaNonPagedPoolUsage: usize,
            PagefileUsage: usize,
            PeakPagefileUsage: usize,
        }
        extern "system" {
            fn K32GetProcessMemoryInfo(
                process: *mut core::ffi::c_void,
                ppsmemCounters: *mut PROCESS_MEMORY_COUNTERS,
                cb: u32,
            ) -> i32;
        }
        unsafe {
            use windows_sys::Win32::System::Threading::GetCurrentProcess;
            let mut pmc = std::mem::zeroed::<PROCESS_MEMORY_COUNTERS>();
            pmc.cb = std::mem::size_of::<PROCESS_MEMORY_COUNTERS>() as u32;
            if K32GetProcessMemoryInfo(GetCurrentProcess() as *mut _, &mut pmc, pmc.cb) != 0 {
                return (pmc.WorkingSetSize as f64) / (1024.0 * 1024.0);
            }
        }
    }
    0.0
}

fn run_hidden(program: &str, args: &[&str]) -> Result<String, String> {
    let out = Command::new(program)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Failed spawning {program}: {e}"))?;
    let stdout = String::from_utf8_lossy(&out.stdout).to_string();
    let stderr = String::from_utf8_lossy(&out.stderr).to_string();
    if out.status.success() {
        Ok(stdout)
    } else {
        Err(format!("{stdout} {stderr}").trim().to_string())
    }
}

pub fn resolve_server_ipv4s(host: &str, port: u16) -> Vec<Ipv4Addr> {
    let mut ips = Vec::new();
    let h = host.trim();
    if let Ok(IpAddr::V4(ip)) = h.parse::<IpAddr>() {
        ips.push(ip);
        return ips;
    }
    if let Ok(addrs) = (h, port).to_socket_addrs() {
        for addr in addrs {
            if let IpAddr::V4(ip) = addr.ip() {
                if !ips.contains(&ip) {
                    ips.push(ip);
                }
            }
        }
    }
    ips
}

/// Computes sorted disjoint IPv4 ranges covering 0.0.0.0..=255.255.255.255
/// minus private/loopback/multicast ranges and the excluded VPN server IPs.
pub fn compute_ipv4_complement_ranges(excluded_ips: &[Ipv4Addr]) -> String {
    let mut exclusions: Vec<(u32, u32)> = vec![
        (u32::from(Ipv4Addr::new(0, 0, 0, 0)), u32::from(Ipv4Addr::new(0, 255, 255, 255))),
        (u32::from(Ipv4Addr::new(10, 0, 0, 0)), u32::from(Ipv4Addr::new(10, 255, 255, 255))),
        (u32::from(Ipv4Addr::new(127, 0, 0, 0)), u32::from(Ipv4Addr::new(127, 255, 255, 255))),
        (u32::from(Ipv4Addr::new(169, 254, 0, 0)), u32::from(Ipv4Addr::new(169, 254, 255, 255))),
        (u32::from(Ipv4Addr::new(172, 16, 0, 0)), u32::from(Ipv4Addr::new(172, 31, 255, 255))),
        (u32::from(Ipv4Addr::new(192, 168, 0, 0)), u32::from(Ipv4Addr::new(192, 168, 255, 255))),
        (u32::from(Ipv4Addr::new(224, 0, 0, 0)), u32::from(Ipv4Addr::new(255, 255, 255, 255))),
    ];
    for &ip in excluded_ips {
        let v = u32::from(ip);
        exclusions.push((v, v));
    }
    exclusions.sort_unstable_by_key(|r| r.0);

    // Merge overlapping exclusions
    let mut merged: Vec<(u32, u32)> = Vec::new();
    for (s, e) in exclusions {
        if let Some(last) = merged.last_mut() {
            if s <= last.1.saturating_add(1) {
                if e > last.1 {
                    last.1 = e;
                }
                continue;
            }
        }
        merged.push((s, e));
    }

    let mut blocked = Vec::new();
    let mut cursor: u64 = 0;
    for (s, e) in merged {
        let s64 = s as u64;
        let e64 = e as u64;
        if cursor < s64 {
            let a = Ipv4Addr::from(cursor as u32);
            let b = Ipv4Addr::from((s64 - 1) as u32);
            if a == b {
                blocked.push(a.to_string());
            } else {
                blocked.push(format!("{a}-{b}"));
            }
        }
        cursor = e64 + 1;
    }
    if cursor <= u32::MAX as u64 {
        let a = Ipv4Addr::from(cursor as u32);
        let b = Ipv4Addr::from(u32::MAX);
        if a == b {
            blocked.push(a.to_string());
        } else {
            blocked.push(format!("{a}-{b}"));
        }
    }
    blocked.join(",")
}

pub fn apply_kill_switch(server_ips: &[Ipv4Addr]) -> Result<(), String> {
    if !is_elevated() {
        return Err("Administrator privileges required for Firewall Kill Switch".into());
    }
    clear_kill_switch();

    let remote_block_list = compute_ipv4_complement_ranges(server_ips);
    // Block outbound internet traffic from any unicast source IP EXCEPT VortexTUN (172.24.0.1-172.24.0.3)
    // and excluding the VPN server IP & private LAN/loopback/multicast ranges.
    // Avoid 0.0.0.0 and 255.255.255.255 in netsh localip which triggers error (0x2) on Windows 10/11.
    let local_non_tun = "1.0.0.0-172.24.0.0,172.24.0.4-223.255.255.255";

    let v4_netsh = run_hidden(
        "netsh",
        &[
            "advfirewall",
            "firewall",
            "add",
            "rule",
            &format!("name={KS_RULE_V4}"),
            "dir=out",
            "action=block",
            "profile=any",
            "enable=yes",
            &format!("localip={local_non_tun}"),
            &format!("remoteip={remote_block_list}"),
        ],
    );

    if let Err(netsh_err) = v4_netsh {
        // Fallback to NetSecurity PowerShell module if netsh advfirewall store returns (0x2)
        let local_ps = local_non_tun
            .split(',')
            .map(|s| format!("'{s}'"))
            .collect::<Vec<_>>()
            .join(",");
        let remote_ps = remote_block_list
            .split(',')
            .map(|s| format!("'{s}'"))
            .collect::<Vec<_>>()
            .join(",");
        let ps = format!(
            "New-NetFirewallRule -Name '{KS_RULE_V4}' -DisplayName '{KS_RULE_V4}' -Direction Outbound -Action Block -Profile Any -Enabled True -LocalAddress @({local_ps}) -RemoteAddress @({remote_ps}) -ErrorAction Stop | Out-Null"
        );
        run_hidden(
            "powershell",
            &["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &ps],
        )
        .map_err(|ps_err| format!("{netsh_err}; fallback failed: {ps_err}"))?;
    }

    // Block outbound global IPv6 leaks on non-TUN interfaces
    if run_hidden(
        "netsh",
        &[
            "advfirewall",
            "firewall",
            "add",
            "rule",
            &format!("name={KS_RULE_V6}"),
            "dir=out",
            "action=block",
            "profile=any",
            "enable=yes",
            "localip=fe80::/10,2000::/3",
            "remoteip=2000::/3",
        ],
    )
    .is_err()
    {
        let _ = run_hidden(
            "powershell",
            &[
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                &format!(
                    "New-NetFirewallRule -Name '{KS_RULE_V6}' -DisplayName '{KS_RULE_V6}' -Direction Outbound -Action Block -Profile Any -Enabled True -LocalAddress @('fe80::/10','2000::/3') -RemoteAddress '2000::/3' -ErrorAction SilentlyContinue | Out-Null"
                ),
            ],
        );
    }

    Ok(())
}

pub fn clear_kill_switch() {
    let _ = run_hidden(
        "netsh",
        &["advfirewall", "firewall", "delete", "rule", &format!("name={KS_RULE_V4}")],
    );
    let _ = run_hidden(
        "netsh",
        &["advfirewall", "firewall", "delete", "rule", &format!("name={KS_RULE_V6}")],
    );
    if is_elevated() && kill_switch_rules_present() {
        let _ = run_hidden(
            "powershell",
            &[
                "-NoProfile",
                "-ExecutionPolicy",
                "Bypass",
                "-Command",
                "Get-NetFirewallRule -ErrorAction SilentlyContinue | Where-Object { $_.DisplayName -like 'VortexVPN_KillSwitch_*' -or $_.DisplayName -like 'X-Tunnel-KillSwitch*' } | Remove-NetFirewallRule -ErrorAction SilentlyContinue",
            ],
        );
    }
}

pub fn kill_switch_rules_present() -> bool {
    run_hidden(
        "netsh",
        &["advfirewall", "firewall", "show", "rule", &format!("name={KS_RULE_V4}")],
    )
    .is_ok()
}

pub fn flush_dns() {
    let _ = run_hidden("ipconfig", &["/flushdns"]);
}

pub fn fix_xbox_uwp_loopback() -> Result<String, String> {
    if !is_elevated() {
        return Err("Run as Administrator to configure Xbox / UWP Loopback Exemptions".into());
    }
    let ps_cmd = "Get-AppxPackage | Where-Object { $_.Name -match 'Xbox|Gaming|Microsoft.Store' } | ForEach-Object { CheckNetIsolation.exe LoopbackExempt -a -n=$($_.PackageFamilyName) | Out-Null; $_.Name }";
    let out = Command::new("powershell")
        .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", ps_cmd])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|e| format!("Failed updating UWP exemptions: {e}"))?;

    let count = String::from_utf8_lossy(&out.stdout)
        .lines()
        .filter(|l| !l.trim().is_empty())
        .count();
    Ok(format!("Exempted {count} Xbox / Gaming / Store UWP packages for local proxy/TUN compatibility"))
}

pub fn set_system_proxy(enable: bool, port: u16) -> Result<(), String> {
    #[cfg(windows)]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::System::Registry::{
            RegCloseKey, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE,
            REG_DWORD, REG_SZ,
        };

        let subkey: Vec<u16> = OsStr::new("Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings\0")
            .encode_wide()
            .collect();
        let mut hkey: HKEY = std::ptr::null_mut();
        let st = unsafe {
            RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_SET_VALUE, &mut hkey)
        };
        if st != 0 {
            return Err(format!("RegOpenKeyExW failed: {st}"));
        }

        let name_enable: Vec<u16> = OsStr::new("ProxyEnable\0").encode_wide().collect();
        let val_enable: u32 = if enable { 1 } else { 0 };
        unsafe {
            RegSetValueExW(
                hkey,
                name_enable.as_ptr(),
                0,
                REG_DWORD,
                &val_enable as *const u32 as *const u8,
                std::mem::size_of::<u32>() as u32,
            );
        }

        if enable {
            let name_srv: Vec<u16> = OsStr::new("ProxyServer\0").encode_wide().collect();
            let val_srv: Vec<u16> = OsStr::new(&format!("127.0.0.1:{port}\0"))
                .encode_wide()
                .collect();
            let name_ovr: Vec<u16> = OsStr::new("ProxyOverride\0").encode_wide().collect();
            let val_ovr: Vec<u16> = OsStr::new("localhost;127.*;10.*;172.16.*;192.168.*;<local>\0")
                .encode_wide()
                .collect();
            unsafe {
                RegSetValueExW(
                    hkey,
                    name_srv.as_ptr(),
                    0,
                    REG_SZ,
                    val_srv.as_ptr() as *const u8,
                    (val_srv.len() * 2) as u32,
                );
                RegSetValueExW(
                    hkey,
                    name_ovr.as_ptr(),
                    0,
                    REG_SZ,
                    val_ovr.as_ptr() as *const u8,
                    (val_ovr.len() * 2) as u32,
                );
            }
        }
        unsafe {
            RegCloseKey(hkey);
        }

        // Notify WinINet of proxy change
        #[link(name = "wininet")]
        extern "system" {
            fn InternetSetOptionW(
                hinternet: *mut core::ffi::c_void,
                dwoption: u32,
                lpbuffer: *mut core::ffi::c_void,
                dwbufferlength: u32,
            ) -> i32;
        }
        unsafe {
            InternetSetOptionW(std::ptr::null_mut(), 39, std::ptr::null_mut(), 0); // INTERNET_OPTION_SETTINGS_CHANGED
            InternetSetOptionW(std::ptr::null_mut(), 37, std::ptr::null_mut(), 0); // INTERNET_OPTION_REFRESH
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (enable, port);
        Ok(())
    }
}

pub fn is_system_proxy_enabled() -> bool {
    #[cfg(windows)]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::System::Registry::{
            RegCloseKey, RegOpenKeyExW, RegQueryValueExW, HKEY, HKEY_CURRENT_USER, KEY_QUERY_VALUE,
        };

        let subkey: Vec<u16> = OsStr::new("Software\\Microsoft\\Windows\\CurrentVersion\\Internet Settings\0")
            .encode_wide()
            .collect();
        let mut hkey: HKEY = std::ptr::null_mut();
        if unsafe { RegOpenKeyExW(HKEY_CURRENT_USER, subkey.as_ptr(), 0, KEY_QUERY_VALUE, &mut hkey) } != 0 {
            return false;
        }
        let name_enable: Vec<u16> = OsStr::new("ProxyEnable\0").encode_wide().collect();
        let mut val: u32 = 0;
        let mut size: u32 = 4;
        let ok = unsafe {
            RegQueryValueExW(
                hkey,
                name_enable.as_ptr(),
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &mut val as *mut u32 as *mut u8,
                &mut size,
            )
        };
        unsafe { RegCloseKey(hkey) };
        ok == 0 && val == 1
    }
    #[cfg(not(windows))]
    {
        false
    }
}

pub fn is_tun_interface_up() -> bool {
    // Fast check via ipconfig without flashing console window
    run_hidden("ipconfig", &[])
        .map(|s| s.contains("VortexTUN"))
        .unwrap_or(false)
}

pub struct ConnectPreflightResult {
    pub physical_iface: Option<String>,
    pub competing_adapters: Vec<String>,
    pub cleared_fw_rules: usize,
}

/// Runs orphan cleanup, firewall rule cleanup & adapter detection in a single PowerShell VM
/// instead of spawning 4 concurrent PowerShell processes on every connect/switch.
pub fn run_connect_preflight(core_exe: &std::path::Path) -> ConnectPreflightResult {
    let exe_esc = core_exe.to_string_lossy().replace('\'', "''");
    let elev = if is_elevated() { "1" } else { "0" };
    let ps = format!(
        "Get-CimInstance Win32_Process -Filter \"Name = 'sing-box.exe'\" -ErrorAction SilentlyContinue | Where-Object {{ $_.ExecutablePath -and $_.ExecutablePath.Equals('{exe_esc}', [System.StringComparison]::OrdinalIgnoreCase) }} | ForEach-Object {{ Stop-Process -Id $_.ProcessId -Force -ErrorAction SilentlyContinue }}; \
         $fwCount = 0; \
         if ({elev} -eq 1) {{ \
           $rules = Get-NetFirewallRule -DisplayName 'X-Tunnel-KillSwitch*' -ErrorAction SilentlyContinue; \
           $fwCount = ($rules | Measure-Object).Count; \
           if ($fwCount -gt 0) {{ $rules | Remove-NetFirewallRule -ErrorAction SilentlyContinue }} \
         }}; \
         $phys = ''; \
         $comp = @(); \
         $routes = Get-NetRoute -AddressFamily IPv4 -DestinationPrefix '0.0.0.0/0','0.0.0.0/1' -ErrorAction SilentlyContinue | Sort-Object RouteMetric, InterfaceMetric; \
         foreach ($r in $routes) {{ \
           $adp = Get-NetAdapter -InterfaceIndex $r.InterfaceIndex -ErrorAction SilentlyContinue; \
           if (-not $adp -or $adp.Status -ne 'Up') {{ continue }}; \
           if (-not $phys -and $r.DestinationPrefix -eq '0.0.0.0/0' -and $r.NextHop -ne '0.0.0.0' -and $adp.HardwareInterface -and $adp.InterfaceDescription -notmatch 'sing-tun|Wintun|TUN|TAP|WireGuard|Vortex|X-Tunnel|NetMod|WARP|Tailscale|ZeroTier|Hyper-V|VMware|VirtualBox|Loopback|Virtual|Radmin|Hamachi') {{ \
             $hasRealIp = @(Get-NetIPAddress -InterfaceIndex $adp.ifIndex -AddressFamily IPv4 -ErrorAction SilentlyContinue | Where-Object {{ $_.IPAddress -notlike '169.254.*' -and $_.IPAddress -ne '127.0.0.1' }}).Count -gt 0; \
             if ($hasRealIp) {{ $phys = $adp.Name }} \
           }}; \
           if ($adp.Name -ne 'VortexTUN' -and ($adp.Name -match 'TUN|TAP|X-Tunnel|WireGuard|NetMod|WARP' -or $adp.InterfaceDescription -match 'sing-tun|Wintun|TAP-Windows|WireGuard|X-Tunnel|CloudflareWARP')) {{ \
             $comp += $adp.Name \
           }} \
         }}; \
         Write-Output \"IFACE=$phys\"; \
         Write-Output \"COMP=$((@($comp | Select-Object -Unique)) -join '|')\"; \
         Write-Output \"FW=$fwCount\""
    );
    let mut res = ConnectPreflightResult {
        physical_iface: None,
        competing_adapters: Vec::new(),
        cleared_fw_rules: 0,
    };
    if let Ok(out) = run_hidden("powershell", &["-NoProfile", "-ExecutionPolicy", "Bypass", "-Command", &ps]) {
        for line in out.lines() {
            let trimmed = line.trim();
            if let Some(v) = trimmed.strip_prefix("IFACE=") {
                if !v.trim().is_empty() {
                    res.physical_iface = Some(v.trim().to_string());
                }
            } else if let Some(v) = trimmed.strip_prefix("COMP=") {
                res.competing_adapters = v
                    .split('|')
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                    .map(|s| s.to_string())
                    .collect();
            } else if let Some(v) = trimmed.strip_prefix("FW=") {
                res.cleared_fw_rules = v.trim().parse::<usize>().unwrap_or(0);
            }
        }
    }
    res
}

pub struct SingleInstanceGuard {
    #[cfg(windows)]
    handle: isize,
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        #[cfg(windows)]
        if self.handle != 0 {
            unsafe {
                windows_sys::Win32::Foundation::CloseHandle(self.handle as *mut _);
            }
        }
    }
}

pub fn try_acquire_single_instance(wait_for_handoff: bool) -> Option<SingleInstanceGuard> {
    #[cfg(windows)]
    {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
        use windows_sys::Win32::System::Threading::CreateMutexW;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            FindWindowW, SetForegroundWindow, ShowWindow, SW_RESTORE, SW_SHOW,
        };

        let name: Vec<u16> = OsStr::new("Local\\VortexVPN_SingleInstance_Mutex\0")
            .encode_wide()
            .collect();
        let retries = if wait_for_handoff { 25 } else { 1 };
        for _ in 0..retries {
            let h = unsafe { CreateMutexW(std::ptr::null(), 1, name.as_ptr()) };
            if !h.is_null() {
                let err = unsafe { GetLastError() };
                if err != ERROR_ALREADY_EXISTS {
                    return Some(SingleInstanceGuard { handle: h as isize });
                }
                unsafe { CloseHandle(h) };
            }
            if wait_for_handoff {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }

        // Bring existing hidden or minimized VortexVPN window to foreground
        let title: Vec<u16> = OsStr::new("VortexVPN\0")
            .encode_wide()
            .collect();
        unsafe {
            let hwnd = FindWindowW(std::ptr::null(), title.as_ptr());
            if !hwnd.is_null() {
                ShowWindow(hwnd, SW_SHOW);
                ShowWindow(hwnd, SW_RESTORE);
                SetForegroundWindow(hwnd);
            }
        }
        None
    }
    #[cfg(not(windows))]
    {
        let _ = wait_for_handoff;
        Some(SingleInstanceGuard {})
    }
}

pub fn launch_installer_update(installer_path: &str, silent_relaunch: bool) -> Result<(), String> {
    let target = std::path::Path::new(installer_path);
    if !target.exists() {
        return Err(format!("LOCAL_INSTALLER_MISSING: File not found ({installer_path})"));
    }
    let expected_dir = std::env::temp_dir().join("VortexVPN-Updates");
    let canon_target = std::fs::canonicalize(target)
        .map_err(|_| "Blocked installer path validation error".to_string())?;
    let canon_dir = std::fs::canonicalize(&expected_dir)
        .map_err(|_| "Blocked installer outside update cache directory".to_string())?;
    if !canon_target.starts_with(&canon_dir)
        || !canon_target
            .extension()
            .is_some_and(|e| e.eq_ignore_ascii_case("exe"))
    {
        return Err("Blocked untrusted installer path outside %TEMP%\\VortexVPN-Updates".into());
    }
    #[cfg(windows)]
    {
        if is_elevated() {
            let mut cmd = Command::new(installer_path);
            if silent_relaunch {
                cmd.args(["/S", "/RELAUNCH"]);
            }
            if cmd.spawn().is_ok() {
                return Ok(());
            }
        }

        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

        let verb_str = if is_elevated() { "open\0" } else { "runas\0" };
        let args_str = if silent_relaunch { "/S /RELAUNCH\0" } else { "\0" };
        let verb: Vec<u16> = OsStr::new(verb_str).encode_wide().collect();
        let file: Vec<u16> = OsStr::new(installer_path).encode_wide().chain(Some(0)).collect();
        let params: Vec<u16> = OsStr::new(args_str).encode_wide().collect();

        let res = unsafe {
            ShellExecuteW(
                std::ptr::null_mut(),
                verb.as_ptr(),
                file.as_ptr(),
                if silent_relaunch { params.as_ptr() } else { std::ptr::null() },
                std::ptr::null(),
                SW_SHOWNORMAL,
            )
        } as isize;
        if res <= 32 {
            let reason = match res {
                2 => "LOCAL_INSTALLER_MISSING: Installer file not found",
                3 => "LOCAL_INSTALLER_MISSING: Installer folder path not found",
                5 => "UAC prompt cancelled or installer blocked by Windows Security",
                _ => "UAC cancelled or file blocked",
            };
            return Err(format!("Failed starting installer ({reason}, code {res})"));
        }
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = (installer_path, silent_relaunch);
        Err("Windows only".into())
    }
}

pub fn read_clipboard_text() -> Result<String, String> {
    #[cfg(windows)]
    unsafe {
        use windows_sys::Win32::System::DataExchange::{
            CloseClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
        };
        use windows_sys::Win32::System::Memory::{GlobalLock, GlobalUnlock};

        const CF_UNICODETEXT: u32 = 13;
        if IsClipboardFormatAvailable(CF_UNICODETEXT) == 0 {
            return Ok(String::new());
        }
        let mut opened = false;
        for _ in 0..4 {
            if OpenClipboard(std::ptr::null_mut()) != 0 {
                opened = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
        }
        if !opened {
            return Err("Clipboard is busy".into());
        }
        let handle = GetClipboardData(CF_UNICODETEXT);
        let result = if handle.is_null() {
            Ok(String::new())
        } else {
            let ptr = GlobalLock(handle) as *const u16;
            if ptr.is_null() {
                Ok(String::new())
            } else {
                let mut len = 0usize;
                while *ptr.add(len) != 0 && len < 4_000_000 {
                    len += 1;
                }
                let slice = std::slice::from_raw_parts(ptr, len);
                let txt = String::from_utf16_lossy(slice);
                GlobalUnlock(handle);
                Ok(txt)
            }
        };
        CloseClipboard();
        result
    }
    #[cfg(not(windows))]
    {
        Err("Windows only".into())
    }
}

pub fn write_clipboard_text(text: &str) -> Result<(), String> {
    #[cfg(windows)]
    unsafe {
        use std::ffi::OsStr;
        use std::os::windows::ffi::OsStrExt;
        use windows_sys::Win32::System::DataExchange::{
            CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData,
        };
        use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

        const CF_UNICODETEXT: u32 = 13;
        let wide: Vec<u16> = OsStr::new(text).encode_wide().chain(Some(0)).collect();
        let bytes = wide.len() * std::mem::size_of::<u16>();

        let hmem = GlobalAlloc(GMEM_MOVEABLE, bytes);
        if hmem.is_null() {
            return Err("GlobalAlloc failed".into());
        }
        let ptr = GlobalLock(hmem) as *mut u16;
        if ptr.is_null() {
            return Err("GlobalLock failed".into());
        }
        std::ptr::copy_nonoverlapping(wide.as_ptr(), ptr, wide.len());
        GlobalUnlock(hmem);

        if OpenClipboard(std::ptr::null_mut()) == 0 {
            return Err("OpenClipboard failed".into());
        }
        EmptyClipboard();
        if SetClipboardData(CF_UNICODETEXT, hmem).is_null() {
            CloseClipboard();
            return Err("SetClipboardData failed".into());
        }
        CloseClipboard();
        Ok(())
    }
    #[cfg(not(windows))]
    {
        let _ = text;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn complement_excludes_private_and_server_ip() {
        let srv = Ipv4Addr::new(104, 21, 50, 12);
        let list = compute_ipv4_complement_ranges(&[srv]);
        assert!(!list.contains("104.21.50.12"));
        assert!(list.contains("104.21.50.11"));
        assert!(list.contains("104.21.50.13"));
        assert!(list.contains("1.0.0.0-9.255.255.255"));
        assert!(!list.contains("192.168."));
        assert!(!list.contains("127."));
    }
}
