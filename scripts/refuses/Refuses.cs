// An app with unsaved work: it asks when its window is closed. Only for the Check workflow.
using System.Windows.Forms;

class Refuses {
    static void Main() {
        var form = new Form { Text = "Unsaved" };
        form.FormClosing += (s, e) => { e.Cancel = MessageBox.Show(form, "Save your work?", "Unsaved", MessageBoxButtons.YesNoCancel) != DialogResult.No; };
        Application.Run(form);
    }
}
