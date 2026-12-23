/** Windows'ta H.264 için işletim sisteminin kodlayıcısı kullanılır: Cisco bileşeni gösterilmez. */
export const isWindows = () => navigator.userAgent.includes('Windows');

/**
 * Yolun parçaları. Ters bölü yalnızca Windows yollarında (`C:\…`, `\\sunucu\…`) ayraçtır; Linux'ta
 * dosya adının parçası olabilir.
 */
export function pathParts(path: string): string[] {
  const windows = /^([A-Za-z]:|\\\\)/.test(path);
  return path.split(windows ? /[\\/]/ : '/').filter(Boolean);
}
