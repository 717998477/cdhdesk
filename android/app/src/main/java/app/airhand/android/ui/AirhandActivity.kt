package app.airhand.android.ui

import android.content.Context
import android.os.Build
import android.os.Bundle
import androidx.activity.ComponentActivity
import androidx.core.app.ActivityCompat
import androidx.lifecycle.lifecycleScope
import app.airhand.android.AirhandApp
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.launch

/** Android 13 起系统负责应用语言和重建界面；旧版在第一次读取资源之前应用语言。 */
abstract class AirhandActivity : ComponentActivity() {
    override fun attachBaseContext(newBase: Context) {
        super.attachBaseContext(newBase)
        AirhandApp.instance.languageOverride()?.let(::applyOverrideConfiguration)
    }

    override fun onResume() {
        super.onResume()
        Recents.apply(this, AirhandApp.instance.settings.value.hideFromRecents)
    }

    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        if (Build.VERSION.SDK_INT < Build.VERSION_CODES.TIRAMISU) {
            val settings = AirhandApp.instance.settings
            val initial = settings.value.language
            lifecycleScope.launch {
                settings.flow.first { it.language != initial }
                ActivityCompat.recreate(this@AirhandActivity)
            }
        }
    }
}
