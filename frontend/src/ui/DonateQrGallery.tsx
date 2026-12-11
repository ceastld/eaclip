import alipayQr from "@repo-about/alipay.png";
import wepayQr from "@repo-about/wepay.png";

export function DonateQrGallery(): JSX.Element {
  return (
    <div className="doc-donate-qr-grid" role="group" aria-label="赞赏二维码">
      <figure className="doc-donate-qr-item doc-donate-qr-item--alipay">
        <img src={alipayQr} alt="支付宝赞赏码" loading="lazy" decoding="async" />
        <figcaption>支付宝</figcaption>
      </figure>
      <figure className="doc-donate-qr-item">
        <img src={wepayQr} alt="微信赞赏码" loading="lazy" decoding="async" />
        <figcaption>微信</figcaption>
      </figure>
    </div>
  );
}
