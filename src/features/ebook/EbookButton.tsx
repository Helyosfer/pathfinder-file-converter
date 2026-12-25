import { useTranslation } from 'react-i18next';
import { Button } from '../../ui/Button';
import { GearIcon } from '../../ui/icons';

/** EPUB düğmesine bitişik küçük düğme: ad, yazar, kapak ve bölümler. `chosen`: bu dosya için seçilmiş ayar var. */
export function EbookButton({ chosen, onClick }: { chosen: boolean; onClick: () => void }) {
  const { t } = useTranslation();
  return (
    <Button
      variant="target"
      className="relative -ml-px max-w-7 rounded-l-none"
      aria-haspopup="dialog"
      aria-label={t('ebook.title')}
      title={t(chosen ? 'ebook.chosen' : 'ebook.open')}
      onClick={onClick}
    >
      <GearIcon className="text-[13px]" />
      {chosen && <span className="absolute top-1 right-1 size-1.5 rounded-full bg-(--k)" />}
    </Button>
  );
}
