/**
 * nyaw が動く OS（Windows と Linux のデスクトップ）の User-Agent か。Android と Windows Phone の User-Agent にも
 * Linux と Windows が入るので除く（ChromeOS は Linux と書かない）。
 */
export const isSupportedOS = (ua: string) =>
  !/Android|Windows Phone/.test(ua) && /Windows NT|Linux/.test(ua);
