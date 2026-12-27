package com.zyrox.vortexvpn

import android.Manifest
import android.annotation.SuppressLint
import android.app.Activity
import android.content.Intent
import android.content.pm.PackageManager
import android.net.Uri
import android.net.VpnService
import android.os.Build
import android.os.Bundle
import android.provider.Settings
import androidx.activity.ComponentActivity
import androidx.activity.compose.rememberLauncherForActivityResult
import androidx.activity.compose.setContent
import androidx.activity.enableEdgeToEdge
import androidx.activity.result.contract.ActivityResultContracts
import androidx.activity.viewModels
import androidx.compose.foundation.background
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Row
import androidx.compose.foundation.layout.Spacer
import androidx.compose.foundation.layout.WindowInsets
import androidx.compose.foundation.layout.fillMaxSize
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.layout.size
import androidx.compose.foundation.layout.statusBarsPadding
import androidx.compose.foundation.layout.width
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.material.icons.Icons
import androidx.compose.material.icons.automirrored.rounded.ListAlt
import androidx.compose.material.icons.rounded.MonitorHeart
import androidx.compose.material.icons.rounded.PowerSettingsNew
import androidx.compose.material.icons.rounded.Settings
import androidx.compose.material.icons.rounded.Shield
import androidx.compose.material.icons.rounded.Speed
import androidx.compose.material3.Icon
import androidx.compose.material3.NavigationBar
import androidx.compose.material3.NavigationBarItem
import androidx.compose.material3.NavigationBarItemDefaults
import androidx.compose.material3.Scaffold
import androidx.compose.material3.SnackbarHost
import androidx.compose.material3.SnackbarHostState
import androidx.compose.material3.Text
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.collectAsState
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableIntStateOf
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.setValue
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.graphics.Color
import androidx.compose.ui.graphics.vector.ImageVector
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import androidx.core.content.ContextCompat
import com.zyrox.vortexvpn.ui.ConfigsScreen
import com.zyrox.vortexvpn.ui.DashboardScreen
import com.zyrox.vortexvpn.ui.ImportConfigDialog
import com.zyrox.vortexvpn.ui.MonitorScreen
import com.zyrox.vortexvpn.ui.SettingsScreen
import com.zyrox.vortexvpn.ui.SpeedTestScreen
import com.zyrox.vortexvpn.ui.SubscriptionDialog
import com.zyrox.vortexvpn.ui.VortexViewModel
import com.zyrox.vortexvpn.ui.theme.VortexColors
import com.zyrox.vortexvpn.ui.theme.VortexVPNTheme

private data class NavTab(val label: String, val icon: ImageVector)

class MainActivity : ComponentActivity() {
    private val viewModel: VortexViewModel by viewModels()

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        enableEdgeToEdge()
        setContent {
            VortexVPNTheme {
                VortexMobileRoot(
                    vm = viewModel,
                    onRequestIgnoreBattery = { openBatteryExemptionPrompt() }
                )
            }
        }
    }

    @SuppressLint("BatteryLife")
    private fun openBatteryExemptionPrompt() {
        runCatching {
            val intent = Intent(Settings.ACTION_REQUEST_IGNORE_BATTERY_OPTIMIZATIONS).apply {
                data = Uri.parse("package:$packageName")
            }
            startActivity(intent)
        }.onFailure {
            runCatching { startActivity(Intent(Settings.ACTION_IGNORE_BATTERY_OPTIMIZATION_SETTINGS)) }
        }
    }
}

@Composable
private fun VortexMobileRoot(
    vm: VortexViewModel,
    onRequestIgnoreBattery: () -> Unit
) {
    val ctx = androidx.compose.ui.platform.LocalContext.current
    val snackState = remember { SnackbarHostState() }
    val toastMsg by vm.toast.collectAsState()
    val profiles by vm.profiles.collectAsState()

    var currentTab by remember { mutableIntStateOf(0) }
    var pendingConnectProfileId by remember { mutableStateOf<String?>(null) }
    var showImportDialog by remember { mutableStateOf(false) }
    var showSubDialog by remember { mutableStateOf(false) }

    val vpnPermissionLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.StartActivityForResult()
    ) { res ->
        if (res.resultCode == Activity.RESULT_OK) {
            vm.connectWithPermissionGranted(pendingConnectProfileId)
        }
        pendingConnectProfileId = null
    }

    val notifLauncher = rememberLauncherForActivityResult(
        ActivityResultContracts.RequestPermission()
    ) { _ -> }

    LaunchedEffect(Unit) {
        if (Build.VERSION.SDK_INT >= Build.VERSION_CODES.TIRAMISU) {
            if (ContextCompat.checkSelfPermission(ctx, Manifest.permission.POST_NOTIFICATIONS) != PackageManager.PERMISSION_GRANTED) {
                notifLauncher.launch(Manifest.permission.POST_NOTIFICATIONS)
            }
        }
    }

    LaunchedEffect(toastMsg) {
        val m = toastMsg ?: return@LaunchedEffect
        snackState.showSnackbar(m)
        vm.clearToast()
    }

    fun requestVpnConnect(profileId: String?) {
        val prep = VpnService.prepare(ctx)
        if (prep != null) {
            pendingConnectProfileId = profileId
            vpnPermissionLauncher.launch(prep)
        } else {
            vm.connectWithPermissionGranted(profileId)
        }
    }

    val tabs = listOf(
        NavTab("Shield", Icons.Rounded.PowerSettingsNew),
        NavTab("Configs", Icons.AutoMirrored.Rounded.ListAlt),
        NavTab("Speed", Icons.Rounded.Speed),
        NavTab("Monitor", Icons.Rounded.MonitorHeart),
        NavTab("Settings", Icons.Rounded.Settings)
    )

    Scaffold(
        modifier = Modifier
            .fillMaxSize()
            .background(VortexColors.BgRoot),
        containerColor = VortexColors.BgRoot,
        contentWindowInsets = WindowInsets(0, 0, 0, 0),
        snackbarHost = { SnackbarHost(hostState = snackState) },
        topBar = {
            Row(
                modifier = Modifier
                    .fillMaxWidth()
                    .background(VortexColors.BgCard)
                    .statusBarsPadding()
                    .padding(horizontal = 16.dp, vertical = 12.dp),
                horizontalArrangement = Arrangement.SpaceBetween,
                verticalAlignment = Alignment.CenterVertically
            ) {
                Row(verticalAlignment = Alignment.CenterVertically) {
                    Icon(
                        imageVector = Icons.Rounded.Shield,
                        contentDescription = null,
                        tint = VortexColors.Cyan,
                        modifier = Modifier.size(22.dp)
                    )
                    Spacer(Modifier.width(8.dp))
                    Text(
                        text = "VortexVPN",
                        color = VortexColors.TextPrimary,
                        fontWeight = FontWeight.Bold,
                        fontSize = 17.sp
                    )
                    Spacer(Modifier.width(6.dp))
                    Box(
                        modifier = Modifier
                            .clip(RoundedCornerShape(6.dp))
                            .background(VortexColors.Cyan.copy(alpha = 0.14f))
                            .padding(horizontal = 6.dp, vertical = 2.dp)
                    ) {
                        Text("v1.0.1", color = VortexColors.Cyan, fontSize = 10.sp, fontWeight = FontWeight.Bold)
                    }
                }
                Text(
                    text = "${profiles.size} Config${if (profiles.size == 1) "" else "s"}",
                    color = VortexColors.TextSecondary,
                    fontSize = 12.sp
                )
            }
        },
        bottomBar = {
            NavigationBar(
                containerColor = VortexColors.BgCard,
                contentColor = VortexColors.TextPrimary
            ) {
                tabs.forEachIndexed { idx, tab ->
                    NavigationBarItem(
                        selected = currentTab == idx,
                        onClick = { currentTab = idx },
                        icon = { Icon(tab.icon, contentDescription = tab.label) },
                        label = { Text(tab.label, fontSize = 10.5.sp, maxLines = 1) },
                        colors = NavigationBarItemDefaults.colors(
                            selectedIconColor = VortexColors.Cyan,
                            selectedTextColor = VortexColors.Cyan,
                            indicatorColor = VortexColors.Cyan.copy(alpha = 0.16f),
                            unselectedIconColor = VortexColors.TextMuted,
                            unselectedTextColor = VortexColors.TextMuted
                        )
                    )
                }
            }
        }
    ) { innerPadding ->
        Box(
            modifier = Modifier
                .fillMaxSize()
                .padding(innerPadding)
        ) {
            when (currentTab) {
                0 -> DashboardScreen(
                    vm = vm,
                    onRequestConnect = { requestVpnConnect(it) },
                    onOpenImport = { showImportDialog = true },
                    onOpenConfigs = { currentTab = 1 },
                    onRequestIgnoreBattery = onRequestIgnoreBattery
                )
                1 -> ConfigsScreen(
                    vm = vm,
                    onRequestConnect = { id ->
                        currentTab = 0
                        requestVpnConnect(id)
                    },
                    onOpenImport = { showImportDialog = true },
                    onOpenSub = { showSubDialog = true }
                )
                2 -> SpeedTestScreen(vm = vm)
                3 -> MonitorScreen(vm = vm)
                4 -> SettingsScreen(
                    vm = vm,
                    onRequestIgnoreBattery = onRequestIgnoreBattery
                )
            }
        }
    }

    if (showImportDialog) {
        ImportConfigDialog(
            onDismiss = { showImportDialog = false },
            onImport = { raw, grp ->
                vm.importRawText(raw, grp)
                showImportDialog = false
            }
        )
    }

    if (showSubDialog) {
        SubscriptionDialog(
            onDismiss = { showSubDialog = false },
            onImportUrl = { url, grp ->
                vm.importSubscriptionUrl(url, grp)
                showSubDialog = false
            }
        )
    }
}
