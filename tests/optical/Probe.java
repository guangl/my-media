import java.awt.Color;
import java.awt.Graphics;
import javax.tv.xlet.Xlet;
import javax.tv.xlet.XletContext;
import org.dvb.event.EventManager;
import org.dvb.event.UserEvent;
import org.dvb.event.UserEventListener;
import org.dvb.event.UserEventRepository;
import org.havi.ui.HComponent;
import org.havi.ui.HScene;
import org.havi.ui.HSceneFactory;

// Synthetic disc program for server integration tests. A key changes the
// entire ARGB plane, so no display, fonts or screenshot comparison are needed.
public final class Probe extends HComponent implements Xlet, UserEventListener {
    private HScene scene;
    private volatile boolean selected;

    public void initXlet(XletContext context) {
        scene = HSceneFactory.getInstance().getDefaultHScene();
        setBounds(0, 0, 720, 480);
        scene.add(this);
        UserEventRepository keys = new UserEventRepository("test");
        keys.addAllArrowKeys();
        EventManager.getInstance().addUserEventListener(this, keys);
    }

    public void startXlet() {
        scene.setVisible(true);
        setVisible(true);
        repaint();
    }

    public void userEventReceived(UserEvent event) {
        selected = true;
        repaint();
    }

    public void paint(Graphics g) {
        g.setColor(selected ? Color.GREEN : Color.RED);
        g.fillRect(0, 0, 720, 480);
    }

    public void pauseXlet() {}

    public void destroyXlet(boolean unconditional) {
        EventManager.getInstance().removeUserEventListener(this);
        scene.remove(this);
    }
}
