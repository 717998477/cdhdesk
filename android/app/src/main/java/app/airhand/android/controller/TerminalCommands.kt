package app.airhand.android.controller

/** 仅在一个终端会话的内存里。直接输入（包括密码）、粘贴和终端输出都不进历史。 */
internal class TerminalCommands {
    var draft = ""
    private val history = mutableListOf<String>()

    fun suggestions(prefix: String = ""): List<String> =
        history.filter { it.startsWith(prefix, ignoreCase = true) }

    fun submitted(command: String) {
        if (command.isBlank() || command.first().isWhitespace() || command.length > 1024 || needsReview(command)) return
        history.remove(command)
        history.add(0, command)
        if (history.size > 40) history.removeAt(history.lastIndex)
    }

    fun clearHistory() = history.clear()

    companion object {
        /** 换行、Esc、制表等即使没有附加回车，也可能触发远端操作。 */
        fun needsReview(text: String) = text.any { it.isISOControl() || it == '\u2028' || it == '\u2029' }
    }
}
