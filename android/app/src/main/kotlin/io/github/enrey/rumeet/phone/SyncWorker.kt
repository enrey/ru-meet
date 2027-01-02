package io.github.enrey.rumeet.phone

import android.content.Context
import androidx.work.Constraints
import androidx.work.CoroutineWorker
import androidx.work.ExistingPeriodicWorkPolicy
import androidx.work.ExistingWorkPolicy
import androidx.work.NetworkType
import androidx.work.OneTimeWorkRequestBuilder
import androidx.work.PeriodicWorkRequestBuilder
import androidx.work.WorkManager
import androidx.work.WorkerParameters
import androidx.work.workDataOf
import java.util.concurrent.TimeUnit
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.sync.Mutex
import kotlinx.coroutines.sync.withLock
import kotlinx.coroutines.withContext

private const val HOURLY = "hourly"
private const val NOW = "now"
private const val ITEM = "item"
private val online = Constraints.Builder().setRequiredNetworkType(NetworkType.CONNECTED).build()
private val one = Mutex()

class SyncWorker(context: Context, parameters: WorkerParameters) : CoroutineWorker(context, parameters) {
    override suspend fun doWork(): Result = one.withLock {
        withContext(Dispatchers.IO) {
            val finished = (applicationContext as RuMeet).sync(inputData.getString(ITEM))
            if (finished) Result.success() else Result.retry()
        }
    }

    companion object {
        fun schedule(context: Context) {
            val work = PeriodicWorkRequestBuilder<SyncWorker>(1, TimeUnit.HOURS).setConstraints(online).build()
            WorkManager.getInstance(context).enqueueUniquePeriodicWork(HOURLY, ExistingPeriodicWorkPolicy.KEEP, work)
        }

        fun now(context: Context, itemId: String? = null) {
            val work = OneTimeWorkRequestBuilder<SyncWorker>()
                .setConstraints(online)
                .setInputData(workDataOf(ITEM to itemId))
                .build()
            val policy = if (itemId == null) ExistingWorkPolicy.KEEP else ExistingWorkPolicy.APPEND_OR_REPLACE
            WorkManager.getInstance(context).enqueueUniqueWork(NOW, policy, work)
        }

        fun cancel(context: Context) {
            WorkManager.getInstance(context).cancelUniqueWork(HOURLY)
            WorkManager.getInstance(context).cancelUniqueWork(NOW)
        }
    }
}
