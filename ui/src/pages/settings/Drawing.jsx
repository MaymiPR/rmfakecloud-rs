// Settings > Drawing pages: the templates and fonts this server draws pages with, so PDFs and previews here look as on
// the tablet. Copies only: nothing on the tablet changes.
import { BackLink, PageHead } from "../../ui/kit";
import { FontsAndTemplates } from "./FontsAndTemplates";

export default function Drawing() {
  return (
    <div className="page narrow">
      <BackLink to="/settings">Settings</BackLink>
      <PageHead title="Drawing pages" />
      <FontsAndTemplates />
    </div>
  );
}
