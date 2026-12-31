import alipayDonateQr from '../../../assets/brand/alipay-donate.jpg'
import { APP_BRAND } from '../../../shared/brand'
import { useLocaleStore } from '../../../stores/locale-store'

/** 关于：应用名、版本、简介与随缘打赏说明。 */
export default function AboutSection() {
  const text = useLocaleStore(s => s.text)
  return (
    <div className="stage-set-rows">
      <div className="stage-set-about">
        <span className="stage-set-about-mark" aria-hidden="true" />
        <div>
          <p className="stage-set-about-name">{APP_BRAND.enName}</p>
          <p className="stage-set-about-version">{text('版本', 'Version')} <span className="pi-num">{__APP_VERSION__}</span></p>
        </div>
      </div>
      <p className="stage-set-about-text">{text(
        '面向长篇小说的本地写作工作台。作品完全存在你的电脑上，提供纯粹的码字体验、作家辅助工具与本地 Agent MCP 协作接口。',
        'A local-first writing studio for long-form fiction. Your books stay on your computer, with distraction-free writing tools and local Agent MCP support.',
      )}</p>

      <section className="wa-about-donate" aria-label={text('支持作者', 'Support the author')}>
        <div className="wa-about-donate-qr-wrap">
          <img
            src={alipayDonateQr}
            alt={text('支付宝打赏收款码', 'Alipay donation QR code')}
            className="wa-about-donate-qr"
          />
          <span className="wa-about-donate-caption">{text('支付宝扫码打赏', 'Alipay QR')}</span>
        </div>
        <div className="wa-about-donate-copy">
          <h3 className="wa-about-donate-title">{text('随缘打赏 · 支持作者', 'Support the Author (Optional)')}</h3>
          <p>
            {text(
              '这款软件由作者个人利用业余时间开发维护，作者经济条件一般。如果你觉得顺手、或者靠这款软件码字赚到稿费了，欢迎随缘打赏一点——一块两块都是爱；如果手头紧、还没赚到钱，那就别破费啦，安心免费用就好。',
              'LeekWriter is maintained independently. If it helps your writing or helps you earn from your stories, any small tip is warmly appreciated; if not, please enjoy it freely with zero pressure.',
            )}
          </p>
          <p className="wa-about-donate-promise">
            {text(
              '无论打赏与否，都绝不影响本软件的任何正常使用。本软件开源免费、永久无广告。',
              'Tipping never affects any feature. LeekWriter is open-source, free, and permanently ad-free.',
            )}
          </p>
        </div>
      </section>
    </div>
  )
}
