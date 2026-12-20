// The few pieces the screen share page was written against, drawn in this app's style.
import Icon from "./Icon";
import Tip from "./Tip";

export const Container = ({ children }) => (
  <div className="page">
    <div className="page-head">
      <div>
        <h1>Screen share</h1>
      </div>
    </div>
    {children}
  </div>
);
export const Alert = ({ children }) => <div className="notice">{children}</div>;
export const Spinner = () => <><span className="spinner" />{" "}</>;
// a title becomes the button's name and the web ui's own tooltip
export const Button = ({ variant, size, className = "", children, style, title, ...rest }) => {
  const button = <button type="button" className="btn small" aria-label={title} style={{ marginLeft: className.includes("ms-") ? "0.6rem" : undefined, ...style }} {...rest}>{children}</button>;
  return title ? <Tip text={title}>{button}</Tip> : button;
};
export const BsGearFill = () => <Icon name="gear" />;
export const BsFullscreenExit = () => <Icon name="shrink" />;
export const BsArrowCounterclockwise = () => <Icon name="ccw" />;
export const BsArrowClockwise = () => <Icon name="cw" />;
