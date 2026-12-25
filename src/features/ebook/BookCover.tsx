/**
 * Kitabın kendisi: kapak resmi kendi oranında, hiç kırpılmadan; resim yoksa üstünde ad ve yazar yazan
 * düz kapak. Fareyle tıklanınca da resim seçtirir; klavyenin yolu altındaki düğmedir.
 */
export function BookCover({
  url,
  title,
  author,
  dropping,
  onClick,
  className = '',
}: {
  url: string | null;
  title: string;
  author: string;
  /** Üstüne resim bırakılabilir. */
  dropping: boolean;
  onClick: () => void;
  className?: string;
}) {
  // Sayfaların kenarı ve gölge; sırt soldadır.
  const pages = '2px 2px 0 var(--color-panel), 3px 3px 0 var(--color-line-2), 0 16px 24px -14px var(--drop)';
  return (
    <div aria-hidden="true" className={`flex items-start justify-center ${className}`} onClick={onClick}>
      <div
        className={`relative flex cursor-pointer overflow-hidden rounded-r-md rounded-l-xs -outline-offset-6 ${
          dropping ? 'outline-2 outline-(--k) outline-dashed' : ''
        }`}
        style={{ boxShadow: pages }}
      >
        {url ? (
          <img src={url} alt="" className="block max-h-51 max-w-full" />
        ) : (
          <div
            className="flex aspect-5/8 w-24 flex-col items-center py-4 pr-2 pl-4 text-center sm:w-32 sm:py-6 sm:pr-3 sm:pl-5"
            style={{ background: 'color-mix(in oklab, var(--k) calc(12% + 11% * var(--tint)), var(--color-panel))' }}
          >
            <span dir="auto" className="line-clamp-5 w-full text-xs leading-snug font-semibold break-words text-text sm:text-[13px]">{title}</span>
            <span dir="auto" className="mt-auto line-clamp-2 w-full text-[10.5px] leading-snug break-words text-text-2 sm:text-[11px]">{author}</span>
          </div>
        )}
        <span
          className="absolute inset-y-0 left-0 w-2"
          style={{
            background: url
              ? 'linear-gradient(90deg, rgb(0 0 0 / 0.28), rgb(255 255 255 / 0.18) 70%, rgb(0 0 0 / 0.16))'
              : 'var(--k)',
          }}
        />
      </div>
    </div>
  );
}
