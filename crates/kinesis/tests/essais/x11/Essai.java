import java.awt.Color;
import java.awt.Dimension;
import javax.swing.JFrame;
import javax.swing.JMenu;
import javax.swing.JMenuBar;
import javax.swing.JMenuItem;
import javax.swing.JPopupMenu;
import javax.swing.SwingUtilities;
import javax.swing.Timer;
import javax.swing.event.MenuEvent;
import javax.swing.event.MenuListener;

/** A window with one menu, in a window of its own, for the essai. */
public class Essai {
    public static void main(String[] args) {
        SwingUtilities.invokeLater(Essai::open);
    }

    static void open() {
        JPopupMenu.setDefaultLightWeightPopupEnabled(false);
        JFrame frame = new JFrame("Essai Java");
        JMenu menu = new JMenu("Fichier");
        menu.setPreferredSize(new Dimension(100, 40));
        for (String name : new String[] {"premiere", "seconde"}) {
            JMenuItem line = new JMenuItem(name);
            line.setPreferredSize(new Dimension(200, 60));
            line.setBackground(Color.RED);
            line.setOpaque(true);
            line.addActionListener(event -> {
                System.out.println(name);
                frame.setTitle(name);
            });
            menu.add(line);
        }
        menu.addMenuListener(new MenuListener() {
            public void menuSelected(MenuEvent event) {
                saySoon(frame, "ouvert");
            }

            public void menuDeselected(MenuEvent event) {}

            public void menuCanceled(MenuEvent event) {}
        });
        JMenuBar bar = new JMenuBar();
        bar.setPreferredSize(new Dimension(300, 40));
        bar.add(menu);
        frame.setJMenuBar(bar);
        frame.getContentPane().setBackground(Color.GREEN);
        frame.setSize(600, 400);
        frame.setVisible(true);
        saySoon(frame, "pret");
    }

    /** The title says where we are, once it is drawn and hears the mouse. */
    static void saySoon(JFrame frame, String title) {
        Timer timer = new Timer(600, event -> frame.setTitle(title));
        timer.setRepeats(false);
        timer.start();
    }
}
